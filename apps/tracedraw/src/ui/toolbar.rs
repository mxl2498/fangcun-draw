//! Standard toolbar and the context-sensitive property bar.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::tools::Tool;
use crate::ui::icons;
use crate::ui::tips::RichTip;
use egui::{Ui, Vec2};
use tracedraw_core::{document::ShapeKind, geometry::Rect, Fill};

fn vsep(ui: &mut Ui) {
    crate::ui::overflow::bar_separator(ui, 6.0);
}

/// A toolbar's row: its items centred across the band the bar is given
/// (#4205). `ui.horizontal` centres them on the height of one line of
/// text, which left the buttons against the top of a taller band.
pub(crate) fn bar_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let h = ui.available_height().max(1.0);
    // In a bar that wraps (the property bar, #4566) the items go on to
    // the next row where the room ends.
    let wraps = ui.layout().main_wrap;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), h),
        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(wraps),
        |ui| {
            let r = add(ui);
            crate::ui::overflow::bar_end(ui);
            r
        },
    )
    .inner
}

/// Standard toolbar buttons: 32 px square with a 20 px icon at the
/// medium button size.
fn std_btn() -> f32 {
    Tokens::bar_button()
}
/// The side of a standard toolbar icon's box at the default button size
/// (20 px at Small, 24 px at Medium; the bars' menu > Customize).
fn std_icon() -> f32 {
    Tokens::bar_icon()
}

fn std_frame(ui: &Ui, rect: egui::Rect, hovered: bool, pressed: bool) {
    crate::theme::paint_icon_button(ui.painter(), rect, hovered, pressed);
}

/// The Save button is lit while the drawing has changes to save (or has
/// never been saved) and pale once it is saved: it
/// looked the same whether the drawing was saved or not (#2640).
pub(crate) fn save_button_lit(app: &App) -> bool {
    app.engine.is_dirty() || app.file.is_none()
}

/// A standard toolbar button; `pressed` draws it pushed in (toggles).
pub(crate) fn std_button(
    ui: &mut Ui,
    action: icons::Action,
    tip: &str,
    enabled: bool,
    pressed: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(std_btn()),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    std_frame(ui, rect, enabled && resp.hovered(), pressed);
    let resp = resp.on_hover_ui(|ui| rich_tip(ui, tip));
    icons::draw_action(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(std_icon())),
        action,
        if enabled {
            Tokens::icon()
        } else {
            Tokens::icon_off()
        },
    );
    resp
}

/// A standard toolbar button that opens a list: the icon with a small
/// down arrow on its right, one button.
fn std_list_button(ui: &mut Ui, action: icons::Action, tip: &str) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(std_btn() + 11.0, std_btn()), egui::Sense::click());
    std_frame(ui, rect, resp.hovered(), resp.is_pointer_button_down_on());
    let resp = resp.on_hover_ui(|ui| rich_tip(ui, tip));
    let icon = egui::Rect::from_center_size(
        egui::pos2(rect.left() + std_btn() / 2.0, rect.center().y),
        Vec2::splat(std_icon()),
    );
    icons::draw_action(ui.painter(), icon, action, Tokens::icon());
    let c = egui::pos2(rect.right() - 7.0, rect.center().y + 1.0);
    ui.painter().add(egui::epaint::PathShape::convex_polygon(
        vec![
            c + Vec2::new(-3.0, -1.5),
            c + Vec2::new(3.0, -1.5),
            c + Vec2::new(0.0, 2.0),
        ],
        Tokens::text_dim(),
        egui::Stroke::NONE,
    ));
    resp
}

/// A button's tip: the title (with its shortcut) in bold on the first
/// line, what it does under it.
pub(crate) fn rich_tip(ui: &mut Ui, tip: &str) {
    crate::ui::tips::show(ui, tip);
}

/// The tip of the standard bar's button `key`: its title and the
/// description kept under `key_desc`.
pub(crate) fn tip(key: &str) -> String {
    // In the browser version a shortcut the browser keeps shows the key
    // that replaces it (#1409).
    let title = crate::shortcuts::shown_in(tr(key));
    format!("{}\n{}", title, tr(&format!("{key}_desc")))
}

/// A Standard toolbar button that reads `label` (a key's name), drawn
/// pressed while `held` (#1499).
pub(crate) fn mod_button(ui: &mut Ui, label: &str, tip: &str, held: bool) -> egui::Response {
    let font = egui::FontId::proportional((std_icon() * 0.55).max(10.0));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Tokens::icon());
    let width = (galley.size().x + 10.0).max(std_btn());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, std_btn()), egui::Sense::click());
    std_frame(ui, rect, resp.hovered(), held);
    let resp = resp.on_hover_ui(|ui| rich_tip(ui, tip));
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, Tokens::icon());
    resp
}

/// The small arrow after a button that opens its list.
fn std_arrow(ui: &mut Ui, id: &str, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(14.0, std_btn()),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let resp = resp.rich_tip(tr("toolbar.more"));
    let _ = id;
    std_frame(ui, rect, enabled && resp.hovered(), false);
    let c = rect.center();
    let color = if enabled {
        Tokens::text_dim()
    } else {
        Tokens::icon_off()
    };
    ui.painter().add(egui::epaint::PathShape::convex_polygon(
        vec![
            c + Vec2::new(-4.0, -2.0),
            c + Vec2::new(4.0, -2.0),
            c + Vec2::new(0.0, 2.5),
        ],
        color,
        egui::Stroke::NONE,
    ));
    resp
}

/// A thin vertical separator between button groups.
pub(crate) fn std_sep(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, std_btn()), egui::Sense::hover());
    let x = rect.center().x.round() + 0.5;
    ui.painter().vline(
        x,
        (rect.top() + 4.0)..=(rect.bottom() - 4.0),
        egui::Stroke::new(1.0, crate::theme::Tokens::border()),
    );
}

/// The zoom levels the zoom box lists.
fn zoom_level_menu(app: &mut App, ui: &mut Ui) {
    for (key, f) in [
        ("toolbar.zoom_to_selected", 0),
        ("toolbar.zoom_to_fit", 1),
        ("toolbar.zoom_to_page", 2),
        ("toolbar.zoom_to_width", 3),
        ("toolbar.zoom_to_height", 4),
    ] {
        if ui.ibutton(key).clicked() {
            match f {
                0 => app.zoom_to_selection(),
                1 => app.zoom_to_fit(),
                2 => app.zoom_to_page(),
                3 => app.zoom_to_page_width(),
                _ => app.zoom_to_page_height(),
            }
            ui.close();
        }
    }
    ui.separator();
    for pct in [10.0, 25.0, 50.0, 75.0, 100.0, 200.0, 400.0, 800.0, 1600.0] {
        if ui.button(format!("{pct:.0}%")).clicked() {
            app.set_zoom_percent(pct);
            ui.close();
        }
    }
}

/// A zoom level as the zoom box shows it: whole percents, with a decimal
/// below 10% so a small zoom never reads 0%.
fn zoom_label(percent: f32) -> String {
    if percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

/// The zoom box: the zoom level as text (type a value and press Enter)
/// and the list of levels behind its arrow.
pub(crate) fn zoom_box_pub(app: &mut App, ui: &mut Ui, id: &str, width: f32) {
    zoom_box(app, ui, id, width)
}

fn zoom_box(app: &mut App, ui: &mut Ui, id: &str, width: f32) {
    let edit_id = egui::Id::new((id, "text"));
    let typed_id = egui::Id::new((id, "typed"));
    let stored = ui.data(|d| d.get_temp::<String>(edit_id));
    let fresh = stored.is_none();
    // Until something is typed the box follows the zoom, even while it
    // has the focus: a level it showed when clicked stayed there while
    // the wheel zoomed on, and was put back when the box let go (#2898).
    let typed = ui.data(|d| d.get_temp::<bool>(typed_id)).unwrap_or(false);
    let mut text = stored
        .filter(|_| typed)
        .unwrap_or_else(|| zoom_label(app.zoom_percent()));
    let field = egui::Frame::new()
        .fill(crate::theme::Tokens::field())
        .stroke(egui::Stroke::new(1.0, Tokens::control_border()))
        .inner_margin(egui::Margin::ZERO);
    let tip = crate::ui::tips::keyed("toolbar.zoom_levels");
    crate::ui::tips::tip_over(ui, tip, |ui| {
        field.show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(|ui| {
                let r = ui.add_sized(
                    [width - 22.0, 24.0],
                    egui::TextEdit::singleline(&mut text)
                        .id(edit_id)
                        .frame(egui::Frame::NONE)
                        .vertical_align(egui::Align::Center)
                        .margin(egui::Margin::symmetric(4, 2)),
                );
                // Typed over, not into: "64" in "58%" was "5864%" (#1329).
                crate::ui::field::select_all_when_focused(ui, &r, fresh, &text);
                if r.changed() {
                    ui.data_mut(|d| d.insert_temp(typed_id, true));
                }
                let typed = typed || r.changed();
                if r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(edit_id, text.clone()));
                } else {
                    ui.data_mut(|d| {
                        d.remove::<String>(edit_id);
                        d.remove::<bool>(typed_id);
                    });
                }
                if r.lost_focus() && typed {
                    // Sums and products too, as in the number fields (#1495).
                    if let Some(v) = crate::ui::field::parse(&text, None) {
                        if v > 0.0 {
                            app.set_zoom_percent(v as f32);
                        }
                    }
                }
                let (arrow, _) =
                    ui.allocate_exact_size(Vec2::new(22.0, 24.0), egui::Sense::hover());
                let resp = ui.interact(arrow, egui::Id::new((id, "arrow")), egui::Sense::click());
                ui.painter().rect_filled(
                    arrow,
                    0.0,
                    if resp.hovered() {
                        crate::theme::Tokens::hovered_row()
                    } else {
                        Tokens::panel_dark()
                    },
                );
                let c = arrow.center();
                ui.painter().add(egui::epaint::PathShape::convex_polygon(
                    vec![
                        c + Vec2::new(-4.0, -2.0),
                        c + Vec2::new(4.0, -2.0),
                        c + Vec2::new(0.0, 2.5),
                    ],
                    Tokens::text_dim(),
                    egui::Stroke::NONE,
                ));
                let levels_id = egui::Id::new((id, "levels"));
                // Down, Alt+Down or F4 on the arrow opens the levels (#1839).
                crate::ui::keynav::list_button_keys(ui.ctx(), &resp, levels_id);
                egui::Popup::menu(&resp)
                    .id(levels_id)
                    .show(|ui| zoom_level_menu(app, ui));
            });
        })
    });
}

pub fn standard_toolbar(app: &mut App, ui: &mut Ui) {
    if app.pixel_edit.is_some() {
        crate::ui::pixel_mode::standard_bar(app, ui);
        return;
    }
    bar_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        ui.set_min_height(std_btn());
        crate::ui::bar_items::draw_bar(app, ui, crate::ui::bar_items::ItemBar::Standard, draw_item);
    });
}

/// The icon of a standard toolbar button, by its id.
pub(crate) fn item_action(id: &str) -> Option<icons::Action> {
    use icons::Action as A;
    Some(match id {
        "new" => A::New,
        "open" => A::Open,
        "save" => A::Save,
        "git_pull" => A::GitPull,
        "git_push" => A::GitPush,
        "print" => A::Print,
        "cut" => A::Cut,
        "copy" => A::Copy,
        "paste" => A::Paste,
        "delete" => A::Delete,
        "undo" => A::Undo,
        "redo" => A::Redo,
        "import" => A::Import,
        "export" => A::Export,
        "publish_pdf" => A::Pdf,
        "fullscreen" => A::Fullscreen,
        "rulers" => A::ShowRulers,
        "grid" => A::ShowGrid,
        "guidelines" => A::ShowGuidelines,
        "snap_off" | "snap_to" => A::SnapOff,
        "options" => A::Options,
        "dockers" => A::Dockers,
        "launch" | "ai" => A::Launch,
        _ => return None,
    })
}

/// The name of a built-in Standard or Zoom toolbar button, by its id, as
/// its tip names it (the Commands page lists them, #836).
pub(crate) fn item_name(id: &str) -> Option<String> {
    let key = match id {
        crate::ui::bar_items::SEP => "options.separator",
        "new" => "toolbar.new",
        "open" => "toolbar.open",
        "save" => "toolbar.save",
        "git_pull" => "toolbar.git_pull",
        "git_push" => "toolbar.git_push",
        "print" => "toolbar.print",
        "cut" => "toolbar.cut",
        "copy" => "toolbar.copy",
        "paste" => "toolbar.paste",
        "delete" => "toolbar.delete",
        "undo" => "toolbar.undo",
        "redo" => "toolbar.redo",
        "import" => "toolbar.import",
        "export" => "toolbar.export",
        "publish_pdf" => "toolbar.publish_pdf",
        "zoom_levels" => "toolbar.zoom_levels",
        "fullscreen" => "toolbar.fullscreen_preview",
        "rulers" => "toolbar.show_rulers",
        "grid" => "toolbar.show_grid",
        "guidelines" => "toolbar.show_guidelines",
        "snap_off" => "toolbar.snap_off",
        "snap_to" => "menu.view.snap_to",
        "options" => "toolbar.options",
        "dockers" => "toolbar.dockers",
        "shift" => "toolbar.mod_shift",
        "ctrl" => "toolbar.mod_ctrl",
        "alt" => "toolbar.mod_alt",
        "launch" => "toolbar.launch",
        "ai" => "toolbar.ai_generate",
        "zoom_in" => "menu.view.zoom_in",
        "zoom_out" => "menu.view.zoom_out",
        "zoom_selected" => "toolbar.zoom_to_selected",
        "zoom_fit" => "toolbar.zoom_to_fit",
        "zoom_page" => "toolbar.zoom_to_page",
        "zoom_width" => "toolbar.zoom_to_width",
        "zoom_height" => "toolbar.zoom_to_height",
        _ => return None,
    };
    Some(tr(key).trim_end_matches("···").to_string())
}

/// The picture of a Zoom toolbar button, by its id.
pub(crate) fn item_pic(id: &str) -> Option<crate::ui::propbar::Pic> {
    use crate::ui::propbar::Pic as P;
    Some(match id {
        "zoom_in" => P::ZoomIn,
        "zoom_out" => P::ZoomOut,
        "zoom_selected" => P::ZoomSelected,
        "zoom_fit" | "zoom_levels" => P::ZoomAll,
        "zoom_page" => P::ZoomPage,
        "zoom_width" => P::ZoomWidth,
        "zoom_height" => P::ZoomHeight,
        _ => return None,
    })
}

/// A toolbar button drawn with a property bar picture.
fn std_pic_button(
    ui: &mut Ui,
    pic: crate::ui::propbar::Pic,
    tip: &str,
    enabled: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(std_btn()),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    std_frame(ui, rect, enabled && resp.hovered(), false);
    let resp = resp.on_hover_ui(|ui| rich_tip(ui, tip));
    crate::ui::propbar::draw_pic(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(std_icon() + 2.0)),
        pic,
        if enabled {
            Tokens::icon()
        } else {
            Tokens::icon_off()
        },
    );
    resp
}

/// A button of the Standard or Zoom toolbar (see `bar_items.rs`): a
/// built-in one by its id, a menu command by its key, a tool by
/// "tool:" and its id. `bar` keeps the lists of a button on both bars
/// apart.
pub(crate) fn draw_item(app: &mut App, ui: &mut Ui, bar: &str, id: &str) {
    // Commands on the drawing are pale without one shown (the Welcome
    // Screen, even with drawings open behind it).
    let doc = app.drawing_shown();
    let has = doc && !app.selection.is_empty();
    match id {
        crate::ui::bar_items::SEP => std_sep(ui),
        "new" => {
            if std_button(ui, icons::Action::New, &tip("toolbar.new"), true, false).clicked() {
                app.request_new_document();
            }
        }
        "open" => {
            if std_button(ui, icons::Action::Open, &tip("toolbar.open"), true, false).clicked() {
                app.open_dialog();
            }
            // Recent drawings behind the Open arrow.
            let recent = app.settings.recent_files.clone();
            let arrow = std_arrow(ui, "open_recent", !recent.is_empty());
            egui::Popup::menu(&arrow)
                .id(egui::Id::new(("open_recent_menu", bar)))
                .show(|ui| {
                    for path in &recent {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        if ui
                            .button(name)
                            .rich_tip(path.display().to_string())
                            .clicked()
                        {
                            app.open_path(path.clone());
                            ui.close();
                        }
                    }
                });
        }
        "save" => {
            let to_save = doc && save_button_lit(app);
            if std_button(
                ui,
                icons::Action::Save,
                &tip("toolbar.save"),
                to_save,
                false,
            )
            .clicked()
            {
                app.save_showing_progress(false);
            }
        }
        // The drawing's Git repository: open a file from it, or save the
        // drawing to it as a commit.
        "git_pull" => {
            if std_button(
                ui,
                icons::Action::GitPull,
                &tip("toolbar.git_pull"),
                true,
                false,
            )
            .clicked()
            {
                app.github.status.clear();
                app.dialog = crate::ui::dialogs::Dialog::GithubOpen(app.github_form(false));
            }
        }
        "git_push" => {
            if std_button(
                ui,
                icons::Action::GitPush,
                &tip("toolbar.git_push"),
                doc,
                false,
            )
            .clicked()
            {
                app.github.status.clear();
                app.dialog = crate::ui::dialogs::Dialog::GithubSave(app.github_form(true));
            }
        }
        "print" => {
            if std_button(ui, icons::Action::Print, &tip("toolbar.print"), doc, false).clicked() {
                app.print();
            }
        }
        "cut" => {
            // While a text is being edited: its selected characters.
            let has = if app.editing_text() {
                app.text_selection_active()
            } else {
                has
            };
            if std_button(ui, icons::Action::Cut, &tip("toolbar.cut"), has, false).clicked() {
                app.cut();
            }
        }
        "copy" => {
            let has = if app.editing_text() {
                app.text_selection_active()
            } else {
                has
            };
            if std_button(ui, icons::Action::Copy, &tip("toolbar.copy"), has, false).clicked() {
                app.copy_with_system();
            }
        }
        "paste" => {
            // A copy made in another program pastes too.
            let can_paste = doc;
            if std_button(
                ui,
                icons::Action::Paste,
                &tip("toolbar.paste"),
                can_paste,
                false,
            )
            .clicked()
            {
                app.paste_any();
            }
        }
        // What the Delete key does, for a finger with no keyboard (#1611).
        "delete" => {
            let can = doc && app.can_delete();
            if std_button(
                ui,
                icons::Action::Delete,
                &tip("toolbar.delete"),
                can,
                false,
            )
            .clicked()
            {
                app.delete_command();
            }
        }
        // Shift, Ctrl and Alt for a finger sat here up to 0.42; they are
        // keys on the drawing now (#1996, touch_modifiers.rs), and a bar
        // kept with them draws nothing in their place.
        "shift" | "ctrl" | "alt" => {}
        // The dockers, which the Touch workspace starts without (#1611).
        "dockers" => {
            if std_button(
                ui,
                icons::Action::Dockers,
                &tip("toolbar.dockers"),
                true,
                app.show_dockers,
            )
            .clicked()
            {
                app.show_dockers = !app.show_dockers;
            }
        }
        // Undo and Redo, each with the list of steps behind its arrow.
        "undo" | "redo" => {
            let undo = id == "undo";
            let steps = if doc {
                let (u, r) = app.engine.history_labels();
                if undo { u } else { r }
            } else {
                Vec::new()
            };
            let (action, key) = if undo {
                (icons::Action::Undo, "toolbar.undo")
            } else {
                (icons::Action::Redo, "toolbar.redo")
            };
            if std_button(ui, action, &tip(key), !steps.is_empty(), false).clicked() {
                if undo {
                    app.undo();
                } else {
                    app.redo();
                }
            }
            let arrow = std_arrow(ui, id, !steps.is_empty());
            egui::Popup::menu(&arrow)
                .id(egui::Id::new((id, "list_menu", bar)))
                .show(|ui| {
                    for (i, label) in steps.iter().rev().enumerate().take(30) {
                        if ui.button(crate::i18n::history_label(label)).clicked() {
                            for _ in 0..=i {
                                if undo {
                                    app.undo();
                                } else {
                                    app.redo();
                                }
                            }
                            ui.close();
                        }
                    }
                });
        }
        "import" => {
            if std_button(
                ui,
                icons::Action::Import,
                &tip("toolbar.import"),
                doc,
                false,
            )
            .clicked()
            {
                app.import();
            }
        }
        "export" => {
            if std_button(
                ui,
                icons::Action::Export,
                &tip("toolbar.export"),
                doc,
                false,
            )
            .clicked()
            {
                // Shift held shows the options whatever the setting says.
                if ui.input(|i| i.modifiers.shift) {
                    app.export_with_options();
                } else {
                    app.export();
                }
            }
        }
        "publish_pdf" => {
            if std_button(
                ui,
                icons::Action::Pdf,
                &tip("toolbar.publish_pdf"),
                doc,
                false,
            )
            .clicked()
            {
                app.publish_pdf();
            }
        }
        "zoom_levels" => {
            if doc {
                zoom_box(app, ui, &format!("{bar}_zoom"), 107.0);
            }
        }
        "fullscreen" => {
            if std_button(
                ui,
                icons::Action::Fullscreen,
                &tip("toolbar.fullscreen_preview"),
                doc,
                false,
            )
            .clicked()
            {
                super::preview::begin(app, ui.ctx(), false);
            }
        }
        "rulers" => {
            if std_button(
                ui,
                icons::Action::ShowRulers,
                &tip("toolbar.show_rulers"),
                doc,
                app.show_rulers,
            )
            .clicked()
            {
                app.show_rulers = !app.show_rulers;
            }
        }
        "grid" => {
            if std_button(
                ui,
                icons::Action::ShowGrid,
                &tip("toolbar.show_grid"),
                doc,
                app.show_grid,
            )
            .clicked()
            {
                app.show_grid = !app.show_grid;
            }
        }
        "guidelines" => {
            if std_button(
                ui,
                icons::Action::ShowGuidelines,
                &tip("toolbar.show_guidelines"),
                doc,
                app.show_guides,
            )
            .clicked()
            {
                app.show_guides = !app.show_guides;
            }
        }
        "snap_off" => {
            if std_button(
                ui,
                icons::Action::SnapOff,
                &tip("toolbar.snap_off"),
                doc,
                app.snap.off,
            )
            .clicked()
            {
                app.snap.off = !app.snap.off;
            }
        }
        "snap_to" => snap_to_button(app, ui, bar, doc),
        "options" => {
            // Options opens its list of option pages.
            let options = std_list_button(ui, icons::Action::Options, &tip("toolbar.options"));
            egui::Popup::menu(&options)
                .id(egui::Id::new(("options_button_menu", bar)))
                .show(|ui| crate::ui::menus::options_items(app, ui));
        }
        "launch" => launch_button(app, ui, bar),
        "ai" => ai_button(app, ui),
        "zoom_in" | "zoom_out" => {
            let zoom_in = id == "zoom_in";
            let (pic, key) = if zoom_in {
                (crate::ui::propbar::Pic::ZoomIn, "menu.view.zoom_in")
            } else {
                (crate::ui::propbar::Pic::ZoomOut, "menu.view.zoom_out")
            };
            if std_pic_button(ui, pic, &tr(key), doc).clicked() {
                app.zoom_step(zoom_in);
            }
        }
        "zoom_selected" => {
            if std_pic_button(
                ui,
                crate::ui::propbar::Pic::ZoomSelected,
                &tr("toolbar.zoom_to_selected"),
                has,
            )
            .clicked()
            {
                app.zoom_to_selection();
            }
        }
        "zoom_fit" => {
            if std_pic_button(
                ui,
                crate::ui::propbar::Pic::ZoomAll,
                &tr("toolbar.zoom_to_fit"),
                doc,
            )
            .clicked()
            {
                app.zoom_to_fit();
            }
        }
        "zoom_page" => {
            if std_pic_button(
                ui,
                crate::ui::propbar::Pic::ZoomPage,
                &tr("toolbar.zoom_to_page"),
                doc,
            )
            .clicked()
            {
                app.zoom_to_page();
            }
        }
        "zoom_width" => {
            if std_pic_button(
                ui,
                crate::ui::propbar::Pic::ZoomWidth,
                &tr("toolbar.zoom_to_width"),
                doc,
            )
            .clicked()
            {
                app.zoom_to_page_width();
            }
        }
        "zoom_height" => {
            if std_pic_button(
                ui,
                crate::ui::propbar::Pic::ZoomHeight,
                &tr("toolbar.zoom_to_height"),
                doc,
            )
            .clicked()
            {
                app.zoom_to_page_height();
            }
        }
        _ => {
            if let Some(t) = crate::ui::bar_items::tool_of(id) {
                tool_item(app, ui, t);
            } else if id.starts_with("menu.") {
                command_item(app, ui, id);
            }
        }
    }
}

/// A toolbox tool as a toolbar button: pushed in while it is the tool.
fn tool_item(app: &mut App, ui: &mut Ui, t: Tool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(std_btn()), egui::Sense::click());
    std_frame(ui, rect, resp.hovered(), app.tool == t);
    let resp = resp.on_hover_ui(|ui| rich_tip(ui, &t.name()));
    icons::draw(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(std_icon())),
        t,
        Tokens::icon(),
    );
    if resp.clicked() {
        app.choose_tool(t);
    }
}

/// A menu command as a toolbar button: its menu picture, or its name
/// when it has none; a click runs it as its menu item would.
fn command_item(app: &mut App, ui: &mut Ui, key: &str) {
    // A macro's button is named "Module.Macro" (#5024).
    let name = crate::macros::command_name(key).map_or_else(|| tr(key), |(n, _)| n);
    let font = egui::FontId::proportional(13.0);
    let picture = crate::ui::menus::has_menu_picture(key);
    let width = if picture {
        std_btn()
    } else {
        ui.painter()
            .layout_no_wrap(name.clone(), font.clone(), Tokens::text())
            .size()
            .x
            + 12.0
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, std_btn()), egui::Sense::click());
    // A toggle (Snap To Objects, Page Border) shows pushed in while on.
    let on = crate::ui::menus::command_on(app, ui.ctx(), key).unwrap_or(false);
    std_frame(ui, rect, resp.hovered(), on);
    let resp = resp.on_hover_ui(|ui| rich_tip(ui, &name));
    if picture {
        crate::ui::menus::draw_menu_picture(
            ui.painter(),
            egui::Rect::from_center_size(rect.center(), Vec2::splat(std_icon())),
            key,
            Tokens::icon(),
        );
    } else {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            name.clone(),
            font,
            Tokens::text(),
        );
    }
    if resp.clicked() && !crate::ui::menus::run_command(app, ui.ctx(), key) {
        app.status = trf("status.command_unavailable", &[("name", &name)]);
    }
}

/// "Snap To" and its arrow open the snapping list.
fn snap_to_button(app: &mut App, ui: &mut Ui, bar: &str, doc: bool) {
    // As wide as its label needs (at least the English size), with
    // room for the arrow.
    let label = tr("menu.view.snap_to");
    let font = egui::FontId::proportional(13.0);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.clone(), font.clone(), Tokens::text())
        .size()
        .x;
    let width = (text_w + 6.0 + 22.0).max(86.0);
    let sense = if doc {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, snap_resp) = ui.allocate_exact_size(Vec2::new(width, std_btn()), sense);
    let snap_resp = snap_resp.rich_tip(crate::ui::tips::pair(
        "menu.view.snap_to",
        "toolbar.snap_to_desc",
    ));
    std_frame(ui, rect, doc && snap_resp.hovered(), false);
    ui.painter().text(
        egui::pos2(rect.left() + 6.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        if doc {
            Tokens::text()
        } else {
            Tokens::text_dim()
        },
    );
    let c = egui::pos2(rect.right() - 9.0, rect.center().y);
    ui.painter().add(egui::epaint::PathShape::convex_polygon(
        vec![
            c + Vec2::new(-4.0, -2.0),
            c + Vec2::new(4.0, -2.0),
            c + Vec2::new(0.0, 2.5),
        ],
        Tokens::text_dim(),
        egui::Stroke::NONE,
    ));
    // The list stays open while its boxes are ticked; the X or a click
    // outside closes it.
    egui::Popup::menu(&snap_resp)
        .id(egui::Id::new(("snap_to_menu", bar)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut app.snap.pixels, tr("menu.view.snap_pixels"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("\u{00D7}").frame(false))
                        .rich_tip(tr("toolbar.snap_close"))
                        .clicked()
                    {
                        ui.close();
                    }
                });
            });
            ui.checkbox(&mut app.snap.grid, tr("menu.view.snap_document_grid"));
            ui.checkbox(
                &mut app.snap.baseline_grid,
                tr("menu.view.snap_baseline_grid"),
            );
            ui.checkbox(&mut app.snap.guides, tr("menu.view.snap_guidelines"));
            ui.checkbox(&mut app.snap.objects, tr("menu.view.snap_objects"));
            ui.checkbox(&mut app.snap.page, tr("menu.view.snap_page"));
            ui.separator();
            ui.checkbox(
                &mut app.snap.alignment_guides,
                tr("menu.view.alignment_guides"),
            );
            ui.checkbox(&mut app.snap.dynamic_guides, tr("menu.view.dynamic_guides"));
        });
}

/// Launch: the other tools that come with the editor.
fn launch_button(app: &mut App, ui: &mut Ui, bar: &str) {
    // Launch: the other tools that come with the editor. An icon with
    // the list arrow, like Options; the name is in the tooltip.
    let launch = std_list_button(ui, icons::Action::Launch, &tip("toolbar.launch"));
    egui::Popup::menu(&launch)
        .id(egui::Id::new(("launch_menu", bar)))
        .show(|ui| {
            if ui.ibutton("menu.tools.font_manager").clicked() {
                app.dialog = crate::ui::dialogs::Dialog::FontManager(Default::default());
                ui.close();
            }
            if crate::ui::tracecut::shown(app) && ui.ibutton("menu.tools.tracecut").clicked() {
                app.open_tracecut();
                ui.close();
            }
            // The image editor on the selected picture, as a double click
            // on it opens it; greyed out with no picture selected.
            let picture = app.selected_bitmap();
            if ui
                .add_enabled(
                    picture.is_some(),
                    crate::ui::btn_icons::Ib::new("menu.tools.image_editor"),
                )
                .on_disabled_hover_text(tr("menu.tools.image_editor_no_picture"))
                .clicked()
            {
                if let Some(id) = picture {
                    app.edit_bitmap_inside(id);
                }
                ui.close();
            }
            if ui.ibutton("menu.window.welcome_screen").clicked() {
                app.show_welcome = true;
                ui.close();
            }
            // Color Management is a settings dialog, not a tool: it is in
            // the Tools menu only.
        });
}

/// AI Generate on the standard toolbar: the AI docker, with the other AI
/// commands in its list.
fn ai_button(app: &mut App, ui: &mut Ui) {
    let label = tr("toolbar.ai_generate");
    let galley = ui.painter().layout_no_wrap(
        label.clone(),
        egui::FontId::proportional(13.0),
        Tokens::text(),
    );
    let w = galley.size().x + 52.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, std_btn()), egui::Sense::click());
    std_frame(ui, rect, resp.hovered(), false);
    let p = ui.painter();
    p.text(
        egui::pos2(rect.left() + 14.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        "\u{2728}",
        egui::FontId::proportional(15.0),
        Tokens::ACCENT,
    );
    p.galley(
        egui::pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0),
        galley,
        Tokens::text(),
    );
    let c = egui::pos2(rect.right() - 9.0, rect.center().y);
    p.add(egui::epaint::PathShape::convex_polygon(
        vec![
            c + Vec2::new(-4.0, -2.0),
            c + Vec2::new(4.0, -2.0),
            c + Vec2::new(0.0, 2.5),
        ],
        Tokens::text_dim(),
        egui::Stroke::NONE,
    ));
    let resp = resp.on_hover_ui(|ui| {
        rich_tip(
            ui,
            &format!(
                "{}\n{}",
                tr("toolbar.ai_generate"),
                tr("toolbar.ai_generate_tip")
            ),
        )
    });
    // The arrow is a button of its own: it opens the list.
    let arrow_rect =
        egui::Rect::from_min_max(egui::pos2(rect.right() - 18.0, rect.top()), rect.max);
    let arrow = ui
        .interact(
            arrow_rect,
            egui::Id::new("ai_menu_arrow"),
            egui::Sense::click(),
        )
        .rich_tip(crate::ui::tips::pair(
            "toolbar.more",
            "toolbar.ai_more_desc",
        ));
    if resp.clicked() && !arrow.clicked() && !arrow.hovered() {
        app.open_ai_generate();
    }
    egui::Popup::menu(&arrow)
        .id(egui::Id::new("ai_menu"))
        .show(|ui| {
            if ui.ibutton("menu.tools.ai_generate").clicked() {
                app.open_ai_generate();
                ui.close();
            }
            if ui.ibutton("menu.object.ai_draw_words").clicked() {
                app.open_ai_drawing();
                ui.close();
            }
            let cutout = app.ai_image_ready() && app.ai_source_bitmap().is_some();
            let tip = app.ai_image_tip().unwrap_or_default();
            if ui
                .add_enabled(
                    cutout,
                    crate::ui::btn_icons::Ib::new("menu.bitmaps.remove_background"),
                )
                .rich_disabled_tip(tip)
                .clicked()
            {
                app.ai_remove_background();
                ui.close();
            }
            ui.separator();
            if ui.ibutton("menu.tools.options_ai").clicked() {
                crate::ui::ai_ui::open_options(app, crate::ui::dialogs::OptionsPage::AiGeneral);
                ui.close();
            }
        });
}

/// Window > Toolbars > Text: font controls as a standalone bar.
pub fn text_toolbar(app: &mut App, ui: &mut Ui) {
    bar_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        text_properties(app, ui);
    });
}

/// Window > Toolbars > Zoom: the zoom levels and the zoom commands as
/// pictures, as on the Zoom tool's property bar (#563).
pub fn zoom_toolbar(app: &mut App, ui: &mut Ui) {
    bar_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        ui.set_min_height(std_btn());
        crate::ui::bar_items::draw_bar(app, ui, crate::ui::bar_items::ItemBar::Zoom, draw_item);
    });
}

/// A toolbar the user made (#3264): the buttons dragged onto it, menu
/// commands named in words when they have no picture; while it has none,
/// a line saying how to give it some (which is also where they drop).
pub fn custom_toolbar(app: &mut App, ui: &mut Ui, slot: u8) {
    let bar = crate::ui::bar_items::ItemBar::Custom(slot);
    bar_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        ui.set_min_height(std_btn());
        if crate::ui::bar_items::items(app, bar).is_empty() {
            ui.label(
                egui::RichText::new(tr("bars.custom_bar_empty"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
        crate::ui::bar_items::draw_bar(app, ui, bar, draw_item);
    });
}

/// Window > Toolbars > Transform.
pub fn transform_toolbar(app: &mut App, ui: &mut Ui) {
    bar_row(ui, |ui| {
        let has = !app.selection.is_empty();
        let mut b = app.selection_bounds().unwrap_or_default();
        let (x0, y0, w, h) = (b.x0, b.y0, b.width(), b.height());
        let mut changed = false;
        // Positions count from the ruler origin.
        let o = app.ruler_origin();
        let (mut rx, mut ry) = (b.x0 - o.x, b.y0 - o.y);
        changed |= unit_value(ui, app, "x", &mut rx, 0.5);
        changed |= unit_value(ui, app, "y", &mut ry, 0.5);
        b.x0 = rx + o.x;
        b.y0 = ry + o.y;
        let mut nw = w;
        let mut nh = h;
        changed |= unit_value(ui, app, "w", &mut nw, 0.5);
        changed |= unit_value(ui, app, "h", &mut nh, 0.5);
        if changed && has && w > 1e-9 && h > 1e-9 {
            let t = tracedraw_core::Affine::translate((b.x0, b.y0))
                * tracedraw_core::Affine::scale_non_uniform(nw / w, nh / h)
                * tracedraw_core::Affine::translate((-x0, -y0));
            app.transform_selection(t);
        }
        vsep(ui);
        if ui
            .add_enabled(has, crate::ui::btn_icons::Ib::new("toolbar.mirror_h_short"))
            .clicked()
        {
            app.mirror(true);
        }
        if ui
            .add_enabled(has, crate::ui::btn_icons::Ib::new("toolbar.mirror_v_short"))
            .clicked()
        {
            app.mirror(false);
        }
        if ui
            .add_enabled(has, crate::ui::btn_icons::Ib::new("toolbar.rotate_90"))
            .clicked()
        {
            let c = app.selection_bounds().unwrap_or_default().center();
            app.transform_selection(tracedraw_core::Affine::rotate_about(
                std::f64::consts::FRAC_PI_2,
                c,
            ));
        }
    });
}

/// A dim label and the control `add` draws after it, both showing the
/// tip of `key`: the label's text in bold and the `key_desc` description.
/// The Speech Balloon tool's bar (#2179): the style, then the tail's
/// width and bend. It shows the selected balloon's settings, and a change
/// goes to the selected balloons and the ones drawn next.
fn balloon_bar(app: &mut App, ui: &mut Ui) {
    use crate::balloons::BalloonStyle;
    let shown = app
        .selected_balloons()
        .first()
        .map(|(_, b, _)| (b.style, b.width, b.bend))
        .unwrap_or((app.balloon_style, app.balloon_width, app.balloon_bend));
    for style in BalloonStyle::ALL {
        if ui
            .iselectable(shown.0 == style, style.key())
            .rich_tip(crate::ui::tips::keyed(style.key()))
            .clicked()
        {
            app.set_balloon_settings(|s, _, _| *s = style);
        }
    }
    let mut width = shown.1;
    if dim_labelled(ui, "balloon.tail_width", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut width)
                .range(5.0..=100.0)
                .suffix(" %"),
        )
    })
    .changed()
    {
        app.set_balloon_settings(|_, w, _| *w = width);
    }
    let mut bend = shown.2;
    if dim_labelled(ui, "balloon.tail_bend", |ui| {
        ui.add(crate::ui::field::NumField::new(&mut bend).range(-100.0..=100.0))
    })
    .changed()
    {
        app.set_balloon_settings(|_, _, b| *b = bend);
    }
    // Text typed inside the selected balloon (discussion #3522).
    if ui
        .add_enabled(
            !app.selected_balloons().is_empty(),
            crate::ui::btn_icons::Ib::new("balloon.add_text"),
        )
        .rich_tip(crate::ui::tips::keyed("balloon.add_text"))
        .clicked()
    {
        app.add_text_in_balloon();
    }
}

/// The Shape Builder's bar (#3220): Add or Delete, what a drag or a click
/// does with the parts (Alt does the other); Keep Originals, a merge
/// leaving the objects it came from as they were; Use Guidelines; Remove
/// Leftovers, Accept deleting what is left of the objects the merges
/// used (#4123); Accept, the shapes
/// built kept and back to the Pick tool; Cancel, the tool's steps since
/// it was chosen undone.
fn shape_builder_bar(app: &mut App, ui: &mut Ui) {
    if ui
        .iselectable(!app.builder.delete_mode, "toolbar.builder_add")
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_add"))
        .clicked()
    {
        app.builder.delete_mode = false;
    }
    if ui
        .iselectable(app.builder.delete_mode, "toolbar.builder_delete")
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_delete"))
        .clicked()
    {
        app.builder.delete_mode = true;
    }
    // Segments only: drags and clicks take segments, never areas
    // (#4746).
    ui.checkbox(&mut app.builder.segment_mode, tr("toolbar.builder_segments"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_segments"));
    vsep(ui);
    builder_colors(app, ui);
    vsep(ui);
    ui.checkbox(&mut app.builder.keep_originals, tr("toolbar.builder_keep"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_keep"));
    // The guidelines cut the objects too (#3558), off by default.
    ui.checkbox(&mut app.builder.use_guides, tr("toolbar.builder_guides"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_guides"));
    // The grid's lines cut them too, its cells are parts (#4390).
    ui.checkbox(&mut app.builder.use_grid, tr("toolbar.builder_grid"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_grid"));
    // The page's edges cut them too, the page is a part (#4458).
    ui.checkbox(&mut app.builder.use_page, tr("toolbar.builder_page"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_page"));
    // Accept deletes what is left of the objects the merges used (#4123),
    // off by default.
    ui.checkbox(&mut app.builder.remove_leftovers, tr("toolbar.builder_leftovers"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_leftovers"));
    vsep(ui);
    let made = app.builder.session_steps > 0;
    if ui
        .ibutton("toolbar.builder_accept")
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_accept"))
        .clicked()
    {
        app.builder_accept();
    }
    if ui
        .add_enabled(made, crate::ui::btn_icons::Ib::new("toolbar.builder_cancel"))
        .rich_tip(crate::ui::tips::keyed("toolbar.builder_cancel"))
        .rich_disabled_tip(crate::ui::tips::keyed("toolbar.builder_cancel"))
        .clicked()
    {
        app.builder_cancel();
    }
}

/// The fill and outline of the shapes the Shape Builder builds next, on
/// its bar as in its right-click menu (#4981, #4744): a swatch each that
/// opens the colour picker, and the way back to the colours of the
/// objects the shapes come from.
fn builder_colors(app: &mut App, ui: &mut Ui) {
    use tracedraw_core::{Color, Fill, Stroke};
    ui.label(tr("context.builder_fill"));
    let mut fill = match &app.builder.fill {
        Some(f) => f.preview_color().unwrap_or(Color::WHITE),
        None => Color::BLACK,
    };
    if crate::ui::color_picker::color_button(ui, &mut fill) {
        app.builder.fill = Some(Fill::Solid(fill));
    }
    ui.label(tr("context.builder_outline"));
    let current = app.builder.outline.clone().flatten();
    let mut line = current.as_ref().map_or(Color::BLACK, |st| st.color);
    if crate::ui::color_picker::color_button(ui, &mut line) {
        let mut st = current.unwrap_or_else(|| Stroke::hairline(line));
        st.color = line;
        app.builder.outline = Some(Some(st));
    }
    let chosen = app.builder.fill.is_some() || app.builder.outline.is_some();
    if ui
        .add_enabled(chosen, crate::ui::btn_icons::Ib::new("context.builder_own_colors"))
        .rich_tip(crate::ui::tips::keyed("context.builder_own_colors"))
        .clicked()
    {
        app.builder.fill = None;
        app.builder.outline = None;
    }
}

pub(crate) fn dim_labelled<R>(ui: &mut Ui, key: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    dim_labelled_as(ui, key, &format!("{key}_desc"), add)
}

/// The Action Lines tool's bar (#1617): lines, parallel or radial, how
/// much lengths vary, the empty middle (radial), width (0: thin lines),
/// how much widths vary and the ends (wide lines), spacing, angle, the
/// oval (radial) or the side lines start from (parallel), and New Random.
fn action_lines_bar(app: &mut App, ui: &mut Ui) {
    use crate::action_lines::Anchor;
    use crate::ui::field::NumField;
    use crate::ui::propbar::{on_bar, MORE_ACTION_VARIATION};
    let variation_on_bar = on_bar(app, MORE_ACTION_VARIATION);
    let a = &mut app.action_lines;
    dim_labelled(ui, "toolbar.lines", |ui| {
        ui.add(NumField::new(&mut a.count).range(2..=500))
    });
    if ui
        .iselectable(!a.radial, "toolbar.parallel")
        .rich_tip(crate::ui::tips::keyed("toolbar.parallel"))
        .clicked()
    {
        a.radial = false;
    }
    if ui
        .iselectable(a.radial, "toolbar.radial")
        .rich_tip(crate::ui::tips::keyed("toolbar.radial"))
        .clicked()
    {
        a.radial = true;
    }
    if a.radial {
        dim_labelled(ui, "toolbar.action_inner", |ui| {
            action_pct(ui, &mut a.inner, 90.0)
        });
    }
    dim_labelled(ui, "toolbar.action_width", |ui| {
        ui.add(
            NumField::new(&mut a.width)
                .range(0.0..=100.0)
                .fixed_decimals(1)
                .suffix(" mm")
                .width(54.0),
        )
    });
    // The variations and the taper: under "···" unless put on the bar
    // (#4568).
    if variation_on_bar {
        action_variation_part(ui, a);
    }
    dim_labelled(ui, "toolbar.action_angle", |ui| {
        ui.add(
            NumField::new(&mut a.angle)
                .range(-360.0..=360.0)
                .fixed_decimals(0)
                .suffix("°")
                .width(46.0),
        )
    });
    if a.radial {
        ui.checkbox(&mut a.oval, tr("toolbar.action_oval"))
            .rich_tip(crate::ui::tips::keyed("toolbar.action_oval"));
    } else {
        dim_labelled(ui, "toolbar.action_anchor", |ui| {
            crate::ui::keynav::ComboBox::from_id_salt("action_anchor")
                .selected_text(tr(a.anchor.key()))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for k in Anchor::ALL {
                        ui.selectable_value(&mut a.anchor, k, tr(k.key()))
                            .rich_tip(crate::ui::tips::keyed("toolbar.action_anchor"));
                    }
                })
        });
    }
    // Even lines and wide lines kept apart (D#5195), both off at first.
    ui.checkbox(&mut a.even, tr("toolbar.action_even"))
        .rich_tip(crate::ui::tips::keyed("toolbar.action_even"));
    if a.width > 0.0 {
        ui.checkbox(&mut a.keep_apart, tr("toolbar.action_keep_apart"))
            .rich_tip(crate::ui::tips::keyed("toolbar.action_keep_apart"));
    }
    if ui
        .ibutton("toolbar.action_reseed")
        .rich_tip(crate::ui::tips::keyed("toolbar.action_reseed"))
        .clicked()
    {
        a.seed = a.seed.wrapping_add(1);
    }
    crate::ui::propbar::more_menu(
        app,
        ui,
        "action_lines",
        &[(MORE_ACTION_VARIATION, "toolbar.action_variation_group", true)],
        |app, ui, _| {
            ui.horizontal(|ui| action_variation_part(ui, &mut app.action_lines));
        },
    );
}

/// A percentage field of the Action Lines bar.
fn action_pct(ui: &mut Ui, v: &mut f64, max: f64) -> egui::Response {
    ui.add(
        crate::ui::field::NumField::new(v)
            .range(0.0..=max)
            .fixed_decimals(0)
            .suffix(" %")
            .width(46.0),
    )
}

/// The Action Lines bar's variations of length, width and spacing, and
/// the taper of filled lines.
fn action_variation_part(ui: &mut Ui, a: &mut crate::action_lines::ActionLines) {
    use crate::action_lines::Taper;
    dim_labelled(ui, "toolbar.action_length_var", |ui| {
        action_pct(ui, &mut a.length_var, 100.0)
    });
    if a.filled() {
        dim_labelled(ui, "toolbar.action_width_var", |ui| {
            action_pct(ui, &mut a.width_var, 100.0)
        });
        dim_labelled(ui, "toolbar.action_taper", |ui| {
            crate::ui::keynav::ComboBox::from_id_salt("action_taper")
                .selected_text(tr(a.taper.key()))
                .width(90.0)
                .show_ui(ui, |ui| {
                    for t in Taper::ALL {
                        ui.selectable_value(&mut a.taper, t, tr(t.key()))
                            .rich_tip(crate::ui::tips::keyed("toolbar.action_taper"));
                    }
                })
        });
    }
    dim_labelled(ui, "toolbar.action_spacing_var", |ui| {
        action_pct(ui, &mut a.spacing_var, 100.0)
    });
}

/// The Brush Strokes tool's bar: the mode list (Preset, Brush, Sprayer,
/// Calligraphic, Expression), the width, then the mode's own fields:
/// the nib angle (Calligraphic), the stroke shape (Preset, Brush), the
/// sprayed shape and spacing (Sprayer), the pressure (Expression). The
/// bar held the calligraphic fields only, with no way to another mode
/// (#1681).
fn brush_strokes_bar(app: &mut App, ui: &mut Ui) {
    let before = media_settings(app);
    brush_strokes_fields(app, ui);
    // Selected brush strokes take what was changed (#4385).
    if media_settings(app) != before && !app.selection.is_empty() {
        app.restyle_selected_media();
    }
}

/// What the Brush Strokes bar sets, to tell a change.
fn media_settings(app: &App) -> (crate::media::MediaMode, usize, [u64; 4]) {
    (
        app.media_mode,
        app.media_preset,
        [
            app.media_width.to_bits(),
            app.media_angle.to_bits(),
            app.media_spacing.to_bits(),
            app.media_pressure.to_bits(),
        ],
    )
}

fn brush_strokes_fields(app: &mut App, ui: &mut Ui) {
    use crate::media::MediaMode;
    dim_labelled_as(ui, "toolbar.brush_mode", "toolbar.brush_mode_desc", |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("brush_mode")
            .selected_text(tr(app.media_mode.key()))
            .width(110.0)
            .show_ui(ui, |ui| {
                for m in MediaMode::ALL {
                    ui.selectable_value(&mut app.media_mode, m, tr(m.key()))
                        .rich_tip_with(|| {
                            format!("{}\n{}", tr(m.key()), tr(&format!("{}_desc", m.key())))
                        });
                }
            });
    });
    dim_labelled_as(ui, "toolbar.width", "docker.media_width_desc", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut app.media_width)
                .speed(0.1)
                .range(0.2..=50.0)
                .suffix(" mm"),
        )
    });
    let shapes: &[&str] = match app.media_mode {
        MediaMode::Preset | MediaMode::Brush => &crate::media::BRUSH_KEYS,
        MediaMode::Sprayer => &crate::media::SPRAY_KEYS,
        MediaMode::Tiles => &crate::media::TILE_KEYS,
        MediaMode::Calligraphic | MediaMode::Expression | MediaMode::Merge => &[],
    };
    if !shapes.is_empty() {
        dim_labelled_as(
            ui,
            "toolbar.stroke_shape",
            "toolbar.stroke_shape_desc",
            |ui| {
                let current = shapes
                    .get(app.media_preset)
                    .or(shapes.first())
                    .map(|k| tr(k))
                    .unwrap_or_default();
                crate::ui::keynav::ComboBox::from_id_salt("brush_shape")
                    .selected_text(current)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for (i, k) in shapes.iter().enumerate() {
                            ui.selectable_value(&mut app.media_preset, i, tr(k))
                                .rich_tip_with(|| {
                                    format!("{}\n{}", tr(k), tr("docker.media_preset_desc"))
                                });
                        }
                    });
            },
        );
    }
    match app.media_mode {
        MediaMode::Calligraphic => {
            dim_labelled_as(ui, "docker.nib_angle", "docker.nib_angle_desc", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut app.media_angle)
                        .speed(1.0)
                        .range(0.0..=180.0)
                        .suffix("°"),
                )
            });
        }
        MediaMode::Sprayer => {
            dim_labelled_as(ui, "docker.spacing", "docker.spray_spacing_desc", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut app.media_spacing)
                        .speed(0.5)
                        .range(1.0..=50.0)
                        .suffix(" mm"),
                )
            });
        }
        MediaMode::Expression => {
            dim_labelled_as(ui, "docker.pressure", "docker.pressure_desc", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut app.media_pressure)
                        .speed(0.05)
                        .range(0.0..=1.0),
                )
            });
        }
        MediaMode::Preset | MediaMode::Brush | MediaMode::Tiles | MediaMode::Merge => {}
    }
}

/// [`dim_labelled`] with the description kept under `desc_key`.
pub(crate) fn dim_labelled_as<R>(
    ui: &mut Ui,
    key: &str,
    desc_key: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let name = tr(key);
    let tip = format!("{}\n{}", name.trim_end_matches(':'), tr(desc_key));
    crate::ui::tips::tip_over(ui, tip, |ui| {
        ui.label(
            egui::RichText::new(&name)
                .color(Tokens::text_dim())
                .size(11.0),
        );
        add(ui)
    })
}

fn unit_value(ui: &mut Ui, app: &App, label: &str, mm: &mut f64, speed: f64) -> bool {
    ui.label(
        egui::RichText::new(label)
            .color(Tokens::text_dim())
            .size(11.0),
    );
    // Positions and sizes of the selection: through the drawing scale.
    let mut v = app.units.world_from_mm(*mm);
    let r = ui.add(
        crate::ui::field::NumField::new(&mut v)
            .speed(speed)
            .length_decimals(app.settings.precision.min(10) as usize)
            .suffix(format!(" {}", app.units.short())),
    );
    // A value typed and applied, or a step of the arrows or the wheel:
    // the field reports each as a change (a step does not take the focus
    // away, so waiting for that applied the first step only).
    if r.changed() {
        *mm = app.units.world_to_mm(v);
    }
    r.changed()
}

/// The style-only brush keeps the ordinary eyedropper's saved options
/// intact. A sample can be used repeatedly until cancelled or replaced.
fn property_brush_bar(app: &mut App, ui: &mut Ui) -> bool {
    if ui
        .iselectable(app.property_brush, "eyedropper.copy_style")
        .rich_tip(crate::ui::tips::keyed("eyedropper.copy_style"))
        .clicked()
    {
        app.toggle_property_brush();
    }
    if !app.property_brush {
        return false;
    }
    let source = app.brush_source();
    let ready = source.is_some_and(|id| app.selection.iter().any(|&target| target != id));
    if ui
        .add_enabled(
            ready,
            crate::ui::btn_icons::Ib::new("eyedropper.apply_selection"),
        )
        .rich_tip(crate::ui::tips::keyed("eyedropper.apply_selection"))
        .rich_disabled_tip(crate::ui::tips::keyed("eyedropper.apply_selection"))
        .clicked()
    {
        app.brush_attributes(&app.selection.clone());
    }
    if ui
        .add_enabled(
            source.is_some(),
            crate::ui::btn_icons::Ib::new("eyedropper.cancel_sample"),
        )
        .rich_tip(crate::ui::tips::keyed("eyedropper.cancel_sample"))
        .clicked()
    {
        app.cancel_brush_sample();
        app.status = tr("hint.bar_attrs");
    }
    let hint = if app.brush_source().is_some() {
        "hint.bar_attrs_apply"
    } else {
        "hint.bar_attrs"
    };
    crate::ui::propbar::bar_hint(ui, tr(hint));
    true
}

pub fn property_bar(app: &mut App, ui: &mut Ui) {
    if app.pixel_edit.is_some() {
        crate::ui::pixel_mode::property_bar(app, ui);
        return;
    }
    bar_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.set_min_height(crate::ui::propbar::BAR_H);
        // The Welcome Screen has no page to set: the bar shows pale.
        if !app.drawing_shown() {
            ui.disable();
        }
        // Fields and lists are white with a grey border.
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = crate::theme::Tokens::field();
        v.widgets.hovered.weak_bg_fill = crate::theme::Tokens::field();
        let shapes = app.selected_rc();
        match app.tool {
            Tool::Shape => shape_tool_bar(app, ui),
            Tool::Pick | Tool::FreeformPick
                if shapes.is_empty() && !app.selected_guides.is_empty() =>
            {
                crate::ui::propbar::guide_bar(app, ui)
            }
            Tool::Pick | Tool::FreeformPick if shapes.is_empty() => page_properties(app, ui),
            Tool::Pick | Tool::FreeformPick
                if shapes
                    .iter()
                    .all(|s| matches!(s.kind, ShapeKind::Text { .. })) =>
            {
                // Text selected with the Pick tool: the object fields, then
                // the text fields. With Options > Edit "Text fields first"
                // (off at first) the text fields come first, where the Text
                // tool's bar has them, so the font, size and style controls
                // stay put when a double click starts editing the text
                // (#5536). A text fitted to a path also gets how it follows
                // the path (placement, distance, mirrors); a separate arm
                // for it came after this one and was never reached (#193).
                if let Some(first) = shapes.first() {
                    let id = first.id;
                    app.sync_text_defaults_from(id);
                }
                if app.settings.text_fields_first {
                    text_properties(app, ui);
                    vsep(ui);
                    object_properties(app, ui);
                    if app.fitted_text().is_some() {
                        vsep(ui);
                        crate::ui::text_path_bar::text_path_bar(app, ui);
                    }
                } else {
                    object_properties(app, ui);
                    vsep(ui);
                    if app.fitted_text().is_some() {
                        crate::ui::text_path_bar::text_path_bar(app, ui);
                        vsep(ui);
                    }
                    text_properties(app, ui);
                }
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::wrap_part(app, ui);
                crate::ui::propbar::arrange_part(app, ui);
            }
            Tool::Pick | Tool::FreeformPick
                if shapes
                    .iter()
                    .all(|s| crate::connectors::Connection::of(s).is_some()) =>
            {
                // Connectors selected with the Pick tool: the object
                // fields, then how they run and their outline.
                object_properties(app, ui);
                vsep(ui);
                crate::ui::connector_bar::connector_bar(app, ui);
            }
            Tool::Pick | Tool::FreeformPick
                if shapes
                    .iter()
                    .all(|s| crate::callouts::Callout::of(s).is_some()) =>
            {
                // Callouts selected with the Pick tool: the object fields,
                // then the callout style.
                object_properties(app, ui);
                vsep(ui);
                crate::ui::callout_bar::callout_bar(app, ui);
            }
            Tool::Pick | Tool::FreeformPick
                if shapes.iter().all(crate::dimensions::is_dimension) =>
            {
                // Dimensions selected with the Pick tool: the object
                // fields, then the dimension style.
                object_properties(app, ui);
                vsep(ui);
                crate::ui::dimension_bar::dimension_bar(app, ui);
            }
            Tool::Pick | Tool::FreeformPick
                if shapes.len() == 1
                    && shapes
                        .first()
                        .is_some_and(|s| matches!(s.kind, ShapeKind::Table(_))) =>
            {
                // A table selected with the Pick tool: the object fields,
                // then the Table tool's fields, so its rows, columns,
                // fill and borders change without a change of tool
                // (#1680).
                object_properties(app, ui);
                vsep(ui);
                crate::ui::table_bar::table_bar(app, ui, false);
            }
            // Several tables selected (a calendar's months) with the
            // option on: the table fields change them all (#5558).
            Tool::Pick | Tool::FreeformPick if app.many_tables().is_some() => {
                object_properties(app, ui);
                vsep(ui);
                crate::ui::table_bar::table_bar(app, ui, false);
            }
            Tool::Pick | Tool::FreeformPick
                if shapes
                    .iter()
                    .all(|s| matches!(s.kind, ShapeKind::Bitmap { .. })) =>
            {
                // Bitmaps selected with the Pick tool: the object fields,
                // then the bitmap commands of the Bitmaps menu.
                object_properties(app, ui);
                vsep(ui);
                bitmap_properties(app, ui);
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::wrap_part(app, ui);
                crate::ui::propbar::arrange_part(app, ui);
            }
            Tool::Pick | Tool::FreeformPick
                if shapes.len() == 1
                    && shapes.first().is_some_and(|s| {
                        s.effects
                            .iter()
                            .any(|e| matches!(e, tracedraw_core::live::Effect::Contour { .. }))
                    }) =>
            {
                // An object with a contour selected with the Pick tool:
                // the object fields, then the contour's, so it changes
                // without a change of tool (#4836).
                object_properties(app, ui);
                vsep(ui);
                crate::ui::contour_bar::contour_controls(app, ui);
                crate::ui::propbar::sep(ui);
                crate::ui::contour_bar::contour_actions(app, ui);
            }
            Tool::Pick | Tool::FreeformPick => {
                object_properties(app, ui);
                // Several objects: grouping, combining and shaping them
                // come right after the object fields, before the fields
                // of single objects, so they stay in view when the bar
                // is longer than the window (#3973).
                let many = shapes.len() >= 2;
                if many {
                    crate::ui::propbar::arrange_part(app, ui);
                }
                crate::ui::propbar::sep(ui);
                if crate::ui::propbar::kind_part(app, ui) {
                    crate::ui::propbar::sep(ui);
                }
                crate::ui::propbar::outline_part(app, ui);
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::order_part(app, ui);
                // A group or a curve of several parts: ungroup it or
                // break it apart.
                if !many {
                    crate::ui::propbar::arrange_part(app, ui);
                }
                // One clip frame: show or hide the dashed outline of its
                // contents, also in Options > Display (#5775).
                if shapes.len() == 1
                    && shapes.first().is_some_and(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
                {
                    crate::ui::propbar::sep(ui);
                    ui.itoggle(
                        &mut app.settings.clip_contents_outline,
                        "toolbar.clip_contents_outline",
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "toolbar.clip_contents_outline",
                        "toolbar.clip_contents_outline_desc",
                    ));
                }
            }
            Tool::Zoom | Tool::Pan => crate::ui::propbar::zoom_bar(app, ui),
            Tool::Rectangle | Tool::ThreePointRectangle => {
                object_properties(app, ui);
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::rectangle_part(app, ui);
                // Nothing selected: the outline of the next one (#1892).
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::outline_part(app, ui);
                if !app.selection.is_empty() {
                    crate::ui::propbar::sep(ui);
                    crate::ui::propbar::order_part(app, ui);
                }
            }
            Tool::Ellipse | Tool::ThreePointEllipse => {
                object_properties(app, ui);
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::ellipse_part(app, ui);
                // Nothing selected: the outline of the next one (#1892).
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::outline_part(app, ui);
                if !app.selection.is_empty() {
                    crate::ui::propbar::sep(ui);
                    crate::ui::propbar::order_part(app, ui);
                }
            }
            Tool::Polygon | Tool::Star => {
                object_properties(app, ui);
                crate::ui::propbar::sep(ui);
                let star = app.tool == Tool::Star;
                crate::ui::propbar::polygon_part(app, ui, star);
                // Nothing selected: the outline of the next one (#1892).
                crate::ui::propbar::sep(ui);
                crate::ui::propbar::outline_part(app, ui);
                if !app.selection.is_empty() {
                    crate::ui::propbar::sep(ui);
                    crate::ui::propbar::order_part(app, ui);
                }
            }
            Tool::Text => text_properties(app, ui),
            Tool::Freehand
            | Tool::Bezier
            | Tool::Pen
            | Tool::Polyline
            | Tool::TwoPointLine
            | Tool::BSpline
            | Tool::CurvaturePen
            | Tool::ThreePointCurve => curve_tool_properties(app, ui),
            Tool::Blend => crate::ui::effect_bars::blend_bar(app, ui),
            Tool::Extrude => crate::ui::extrude_bar::extrude_bar(app, ui),
            Tool::Envelope => crate::ui::envelope_ui::envelope_bar(app, ui),
            Tool::Distort => crate::ui::distort_bar::distort_bar(app, ui),
            Tool::ShapeBuilder => shape_builder_bar(app, ui),
            Tool::Eraser => {
                let mut w = app.units.from_mm(app.eraser_width);
                if dim_labelled(ui, "toolbar.eraser_thickness", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut w)
                            .speed(0.1)
                            .range(0.01..=1000.0)
                            .suffix(format!(" {}", app.units.short())),
                    )
                })
                .changed()
                {
                    app.eraser_width = app.units.to_mm(w).max(0.01);
                }
                if ui
                    .add(egui::Button::new("\u{23FA}").selected(!app.eraser_square))
                    .rich_tip(tr("toolbar.eraser_round"))
                    .clicked()
                {
                    app.eraser_square = false;
                }
                if ui
                    .add(egui::Button::new("\u{25a0}").selected(app.eraser_square))
                    .rich_tip(tr("toolbar.eraser_square"))
                    .clicked()
                {
                    app.eraser_square = true;
                }
                // On pictures: a soft edge and how much it takes (#3043).
                for (key, v) in [
                    ("toolbar.eraser_hardness", &mut app.eraser_hardness),
                    ("toolbar.eraser_strength", &mut app.eraser_strength),
                ] {
                    let mut pct = (*v * 100.0).round();
                    if dim_labelled(ui, key, |ui| {
                        ui.add(
                            crate::ui::field::NumField::new(&mut pct)
                                .speed(1.0)
                                .range(0.0..=100.0)
                                .max_decimals(0)
                                .suffix(" %"),
                        )
                    })
                    .changed()
                    {
                        *v = (pct / 100.0).clamp(0.0, 1.0);
                    }
                }
                crate::ui::propbar::bar_hint(ui, tr("hint.bar_eraser"));
            }
            Tool::Smooth
            | Tool::Smear
            | Tool::Twirl
            | Tool::AttractRepel
            | Tool::Smudge
            | Tool::Roughen => crate::ui::brush_bars::brush_bar(app, ui),
            Tool::VariableOutline => crate::variable_outline::variable_outline_bar(app, ui),
            Tool::Contour => crate::ui::contour_bar::contour_bar(app, ui),
            Tool::Crop => crate::ui::crop_bar::crop_bar(app, ui),
            Tool::Knife => crate::ui::drawing_bars::knife_bar(app, ui),
            Tool::Join => {
                crate::ui::propbar::bar_hint(ui, tr("status_hint.join"));
            }
            Tool::SegmentDelete => {
                // How a drag picks the segments: a box, or a freehand
                // stroke (Alt at the press takes the other, #1150).
                for (freehand, key) in [
                    (false, "segment_delete.marquee"),
                    (true, "segment_delete.freehand"),
                ] {
                    if ui
                        .iselectable(app.segment_freehand == freehand, key)
                        .rich_tip(crate::ui::tips::keyed(key))
                        .clicked()
                    {
                        app.segment_freehand = freehand;
                    }
                }
                // Close what a cut opens (#5301), off by default.
                ui.checkbox(&mut app.segment_close, tr("segment_delete.close"))
                    .rich_tip(tr("segment_delete.close_tip"));
                crate::ui::propbar::sep(ui);
                ui.label(
                    egui::RichText::new(tr(if app.segment_freehand {
                        "segment_delete.hint_freehand"
                    } else {
                        "segment_delete.hint"
                    }))
                    .color(Tokens::text_dim())
                    .size(11.0),
                );
            }
            Tool::Spiral => {
                dim_labelled(ui, "toolbar.revolutions", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut app.spiral_revolutions).range(1..=100),
                    )
                });
                if ui
                    .iselectable(!app.spiral_logarithmic, "toolbar.symmetrical")
                    .rich_tip(crate::ui::tips::keyed("toolbar.symmetrical"))
                    .clicked()
                {
                    app.spiral_logarithmic = false;
                }
                if ui
                    .iselectable(app.spiral_logarithmic, "toolbar.logarithmic")
                    .rich_tip(crate::ui::tips::keyed("toolbar.logarithmic"))
                    .clicked()
                {
                    app.spiral_logarithmic = true;
                }
                if app.spiral_logarithmic {
                    // How fast it widens (#1436).
                    dim_labelled(ui, "toolbar.spiral_expansion", |ui| {
                        ui.add(
                            crate::ui::field::NumField::new(&mut app.settings.spiral_expansion)
                                .range(1..=100),
                        )
                    });
                }
            }
            Tool::GraphPaper => {
                if ui
                    .iselectable(!app.graph_radial, "toolbar.graph_cells")
                    .rich_tip(crate::ui::tips::keyed("toolbar.graph_cells"))
                    .clicked()
                {
                    app.graph_radial = false;
                }
                if ui
                    .iselectable(app.graph_radial, "toolbar.graph_radial")
                    .rich_tip(crate::ui::tips::keyed("toolbar.graph_radial"))
                    .clicked()
                {
                    app.graph_radial = true;
                }
                if app.graph_radial {
                    dim_labelled(ui, "toolbar.rings", |ui| {
                        ui.add(crate::ui::field::NumField::new(&mut app.graph_rings).range(1..=99))
                    });
                    dim_labelled(ui, "toolbar.spokes", |ui| {
                        ui.add(
                            crate::ui::field::NumField::new(&mut app.graph_spokes).range(0..=360),
                        )
                    });
                } else {
                    dim_labelled(ui, "toolbar.rows", |ui| {
                        ui.add(crate::ui::field::NumField::new(&mut app.graph_rows).range(1..=99))
                    });
                    dim_labelled(ui, "toolbar.columns", |ui| {
                        ui.add(crate::ui::field::NumField::new(&mut app.graph_cols).range(1..=99))
                    });
                }
            }
            Tool::ShapeGenerator => crate::shape_gen_tool::shape_gen_bar(app, ui),
            Tool::ActionLines => action_lines_bar(app, ui),
            Tool::CommonShapes => common_shapes_bar(app, ui),
            Tool::Balloon => balloon_bar(app, ui),
            Tool::Table => crate::ui::table_bar::table_bar(app, ui, true),
            Tool::PainterlyBrush => crate::painterly_tool::painterly_bar(app, ui),
            Tool::BrushStrokes => brush_strokes_bar(app, ui),
            Tool::ParallelDimension
            | Tool::HorizontalVerticalDimension
            | Tool::SegmentDimension
            | Tool::AngularDimension => crate::ui::dimension_bar::dimension_bar(app, ui),
            Tool::Callout => crate::ui::callout_bar::callout_bar(app, ui),
            Tool::Connector | Tool::RightAngleConnector | Tool::RoundedConnector => {
                crate::ui::connector_bar::connector_bar(app, ui)
            }
            Tool::AnchorEditing => {
                let id = app.selection.first().copied();
                let n = id
                    .and_then(|id| app.doc().find_shape(id))
                    .map(|s| crate::anchors::custom_anchors(&s.data).len())
                    .unwrap_or(0);
                ui.label(
                    egui::RichText::new(trf("toolbar.anchors_n", &[("n", &n.to_string())]))
                        .color(Tokens::text_dim())
                        .size(11.0),
                );
                if ui
                    .add_enabled(
                        app.anchor_sel.is_some(),
                        crate::ui::btn_icons::Ib::new("toolbar.anchor_delete"),
                    )
                    .clicked()
                {
                    app.delete_selected_anchor();
                }
                if ui
                    .add_enabled(n > 0, crate::ui::btn_icons::Ib::new("toolbar.anchor_clear"))
                    .clicked()
                {
                    if let Some(id) = id {
                        app.clear_anchors(id);
                    }
                }
                crate::ui::propbar::bar_hint(ui, tr("status.anchor_hint"));
            }
            Tool::DropShadow => shadow_bar(app, ui, &shapes),
            Tool::Transparency => {
                // The two ways of the tool: a click makes the whole object
                // evenly transparent, or a drag lays a gradient.
                if ui
                    .iselectable(app.transparency_uniform_mode, "transparency.mode_uniform")
                    .rich_tip(crate::ui::tips::keyed("transparency.mode_uniform"))
                    .clicked()
                {
                    app.set_transparency_way(true);
                    // The selection takes it at once when it has none or
                    // another kind; a uniform one keeps its amount.
                    if !shapes.is_empty() {
                        use crate::mixed::TransparencyField as F;
                        let mut set = app.transparency_default.clone();
                        set.set_kind(0);
                        app.transparency_default = set.clone();
                        app.patch_transparency(&set, &[F::Kind]);
                    }
                }
                if ui
                    .iselectable(!app.transparency_uniform_mode, "transparency.mode_gradient")
                    .rich_tip(crate::ui::tips::keyed("transparency.mode_gradient"))
                    .clicked()
                {
                    app.set_transparency_way(false);
                }
                vsep(ui);
                transparency_part(app, ui);
                if shapes.is_empty() {
                    let hint = if app.transparency_uniform_mode {
                        "transparency.hint_uniform"
                    } else {
                        "transparency.hint"
                    };
                    crate::ui::propbar::bar_hint(ui, tr(hint));
                }
            }
            Tool::FreeTransform => {
                for m in crate::app::FreeTransformMode::ALL {
                    if ui
                        .iselectable(app.free_transform_mode == m, m.label_key())
                        .rich_tip(crate::ui::tips::keyed(m.label_key()))
                        .clicked()
                    {
                        app.free_transform_mode = m;
                    }
                }
                vsep(ui);
                ui.checkbox(
                    &mut app.free_transform_duplicate,
                    tr("toolbar.apply_to_duplicate"),
                )
                .rich_tip(crate::ui::tips::keyed("toolbar.apply_to_duplicate"));
                vsep(ui);
                if !shapes.is_empty() {
                    object_properties(app, ui);
                } else {
                    crate::ui::propbar::bar_hint(ui, tr("hint.bar_free_transform"));
                }
            }
            Tool::ColorEyedropper => {
                let has = app.eyedropper_color.is_some();
                if ui
                    .iselectable(!app.eyedropper_apply, "toolbar.select_color")
                    .rich_tip(crate::ui::tips::keyed("toolbar.select_color"))
                    .clicked()
                {
                    app.eyedropper_apply = false;
                }
                if ui
                    .add_enabled(
                        has,
                        crate::ui::btn_icons::Ib::selectable(app.eyedropper_apply, "toolbar.apply_color"),
                    )
                    .rich_tip(crate::ui::tips::keyed("toolbar.apply_color"))
                    .rich_disabled_tip(crate::ui::tips::keyed("toolbar.apply_color"))
                    .clicked()
                {
                    app.eyedropper_apply = true;
                }
                ui.checkbox(
                    &mut app.settings.eyedropper_sample_after_apply,
                    tr("toolbar.sample_after_apply"),
                )
                .rich_tip(crate::ui::tips::keyed("toolbar.sample_after_apply"));
                ui.checkbox(
                    &mut app.settings.eyedropper_pick_after_apply,
                    tr("toolbar.pick_after_apply"),
                )
                .rich_tip(crate::ui::tips::keyed("toolbar.pick_after_apply"));
                // The next click anywhere in the window, the panels and
                // bars too, samples the colour shown there (#3040).
                if ui
                    .iselectable(app.eyedropper_screen, "toolbar.sample_screen")
                    .rich_tip(crate::ui::tips::keyed("toolbar.sample_screen"))
                    .clicked()
                {
                    app.eyedropper_screen = !app.eyedropper_screen;
                    if app.eyedropper_screen {
                        app.eyedropper_apply = false;
                        app.status = tr("status.sample_screen");
                    }
                }
                vsep(ui);
                dim_labelled(ui, "toolbar.sample_size", |ui| {
                    for n in [1u32, 2, 5] {
                        if ui
                            .selectable_label(app.eyedropper_sample == n, format!("{n}x{n}"))
                            .clicked()
                        {
                            app.eyedropper_sample = n;
                        }
                    }
                });
                vsep(ui);
                if let Some(c) = app.eyedropper_color {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    let [cr, cg, cb] = c.to_rgb8();
                    ui.painter()
                        .rect_filled(r, 2.0, egui::Color32::from_rgb(cr, cg, cb));
                    ui.painter().rect_stroke(
                        r,
                        2.0,
                        egui::Stroke::new(1.0, Tokens::border()),
                        egui::StrokeKind::Inside,
                    );
                    ui.label(
                        egui::RichText::new(crate::app::color_description_in(app.doc(), c))
                            .color(Tokens::text_dim())
                            .size(11.0),
                    );
                } else {
                    crate::ui::propbar::bar_hint(ui, tr("hint.bar_eyedropper"));
                }
            }
            Tool::AttributesEyedropper => {
                if property_brush_bar(app, ui) {
                    return;
                }
                let has = app.eyedropper_attrs.is_some();
                if ui
                    .iselectable(!app.eyedropper_apply, "toolbar.select_attrs")
                    .rich_tip(crate::ui::tips::keyed("toolbar.select_attrs"))
                    .clicked()
                {
                    app.eyedropper_apply = false;
                }
                if ui
                    .add_enabled(
                        has,
                        crate::ui::btn_icons::Ib::selectable(app.eyedropper_apply, "toolbar.apply_attrs"),
                    )
                    .rich_tip(crate::ui::tips::keyed("toolbar.apply_attrs"))
                    .rich_disabled_tip(crate::ui::tips::keyed("toolbar.apply_attrs"))
                    .clicked()
                {
                    app.eyedropper_apply = true;
                }
                ui.checkbox(
                    &mut app.settings.eyedropper_sample_after_apply,
                    tr("toolbar.sample_after_apply"),
                )
                .rich_tip(crate::ui::tips::keyed("toolbar.sample_after_apply"));
                vsep(ui);
                let g = &mut app.eyedropper_groups;
                ui.imenu_button("toolbar.attr_properties", |ui| {
                    ui.checkbox(&mut g.outline, tr("toolbar.attr_outline"));
                    ui.checkbox(&mut g.fill, tr("toolbar.attr_fill"));
                    ui.checkbox(&mut g.text, tr("toolbar.attr_text"));
                    ui.checkbox(&mut g.transparency, tr("toolbar.attr_transparency"));
                })
                .response
                .rich_tip(crate::ui::tips::keyed("toolbar.attr_properties"));
                ui.imenu_button("toolbar.attr_transformations", |ui| {
                    ui.checkbox(&mut g.size, tr("toolbar.attr_size"));
                    ui.checkbox(&mut g.rotation, tr("toolbar.attr_rotation"));
                    ui.checkbox(&mut g.position, tr("toolbar.attr_position"));
                })
                .response
                .rich_tip(crate::ui::tips::keyed("toolbar.attr_transformations"));
                ui.checkbox(&mut g.effects, tr("toolbar.attr_effects"))
                    .rich_tip(crate::ui::tips::keyed("toolbar.attr_effects"));
                vsep(ui);
                ui.label(
                    egui::RichText::new(if has {
                        tr("hint.bar_attrs_apply")
                    } else {
                        tr("hint.bar_attrs")
                    })
                    .color(Tokens::text_dim())
                    .size(11.0),
                );
            }
            Tool::BlockShadow => {
                use tracedraw_core::{geometry::Vec2 as CVec2, live::Effect};
                // The selected object's block shadow, else the defaults.
                let current = shapes.first().and_then(|s| {
                    s.effects.iter().find_map(|e| match e {
                        Effect::BlockShadow {
                            offset,
                            color,
                            gap,
                            expand,
                        } => Some((*offset, *color, *gap, *expand)),
                        _ => None,
                    })
                });
                let (mut offset, mut color, mut gap, mut expand) = current.unwrap_or((
                    CVec2::new(5.0, -5.0),
                    app.block_shadow_color,
                    app.block_shadow_gap,
                    app.block_shadow_expand,
                ));
                let mut changed = false;
                let mut depth = offset.hypot();
                let mut dir = offset.y.atan2(offset.x).to_degrees();
                changed |= dim_labelled_as(ui, "toolbar.depth", "toolbar.block_depth_desc", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut depth)
                            .speed(0.1)
                            .range(0.0..=500.0)
                            .fixed_decimals(2)
                            .suffix(" mm"),
                    )
                })
                .changed();
                changed |= dim_labelled_as(
                    ui,
                    "toolbar.direction",
                    "toolbar.block_direction_desc",
                    |ui| {
                        ui.add(
                            crate::ui::field::NumField::new(&mut dir)
                                .speed(1.0)
                                .range(-180.0..=180.0)
                                .fixed_decimals(1)
                                .suffix("°"),
                        )
                    },
                )
                .changed();
                if changed {
                    let a = dir.to_radians();
                    offset = CVec2::new(depth * a.cos(), depth * a.sin());
                }
                if crate::ui::color_picker::color_button(ui, &mut color) {
                    changed = true;
                }
                changed |= dim_labelled_as(ui, "toolbar.gap", "toolbar.block_gap_desc", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut gap)
                            .speed(0.05)
                            .range(0.0..=50.0)
                            .fixed_decimals(2)
                            .suffix(" mm"),
                    )
                })
                .changed();
                // Expand: the shadow grown all round (#4378).
                changed |= dim_labelled_as(
                    ui,
                    "toolbar.block_expand",
                    "toolbar.block_expand_desc",
                    |ui| {
                        ui.add(
                            crate::ui::field::NumField::new(&mut expand)
                                .speed(0.05)
                                .range(0.0..=100.0)
                                .fixed_decimals(2)
                                .suffix(" mm"),
                        )
                    },
                )
                .changed();
                if changed {
                    app.block_shadow_color = color;
                    app.block_shadow_gap = gap;
                    app.block_shadow_expand = expand;
                    if current.is_some() {
                        app.push_effect(
                            Effect::BlockShadow {
                                offset,
                                color,
                                gap,
                                expand,
                            },
                            true,
                        );
                    }
                }
                vsep(ui);
                if ui
                    .add_enabled(
                        current.is_some(),
                        crate::ui::btn_icons::Ib::new("toolbar.clear_block_shadow"),
                    )
                    .rich_tip(crate::ui::tips::keyed("toolbar.clear_block_shadow"))
                    .clicked()
                {
                    app.remove_effects_of_kind(&Effect::BlockShadow {
                        offset: CVec2::ZERO,
                        color,
                        gap,
                        expand: 0.0,
                    });
                }
                if current.is_none() {
                    crate::ui::propbar::bar_hint(ui, tr("hint.bar_block_shadow"));
                }
            }
            Tool::InnerShadow => inner_shadow_bar(app, ui),
            Tool::InteractiveFill => interactive_fill_bar(app, ui, &shapes),
            Tool::ShapeRecognition | Tool::Sketch => crate::ui::drawing_bars::drawing_bar(app, ui),
            Tool::AreaFill => crate::ui::fill_tool_bars::smart_fill_bar(app, ui),
            Tool::MeshFill => crate::ui::fill_tool_bars::mesh_bar(app, ui),
            t => {
                ui.label(
                    egui::RichText::new(trf("toolbar.tool_n", &[("t", &t.name())]))
                        .color(Tokens::text_dim())
                        .size(11.0),
                );
                if !t.implemented() {
                    ui.label(
                        egui::RichText::new(tr("toolbar.not_implemented"))
                            .color(Tokens::text_dim())
                            .size(11.0),
                    );
                }
            }
        }
        // Draw Inside on the bars of the tools that draw (#3407).
        crate::draw_inside::draw_inside_toggle(app, ui);
    });
}

fn page_properties(app: &mut App, ui: &mut Ui) {
    crate::ui::propbar::page_bar(app, ui);
}

/// The object part of the property bar (position, size, scale, rotation,
/// mirroring); the page's when nothing is selected.
/// The curve tools' bar: the selection's position and size, then (with a
/// selection) its outline width, line style and arrowheads and Close
/// Curve; the Freehand tool's smoothing; the Pen's preview mode and
/// automatic adding and deleting of nodes; with nothing selected, how to
/// finish a curve.
fn curve_tool_properties(app: &mut App, ui: &mut Ui) {
    use crate::ui::propbar::{pic_button, sep, Pic};
    // The leaner bar (#5358): no page controls or nudge distances, only
    // the selection's (or the drawn shape's) position and size.
    if app.settings.drawing_bar_compact {
        if app.selection_bounds().is_some() || crate::ui::propbar::drawn_box(app).is_some() {
            crate::ui::propbar::object_bar(app, ui);
        }
    } else {
        object_properties(app, ui);
    }
    let selected = !app.selection.is_empty();
    // Nothing selected: the outline width, line style and arrowheads of
    // the next curve, set before drawing it (#1892).
    sep(ui);
    crate::ui::propbar::outline_part(app, ui);
    if selected {
        let open = app.selected_rc().iter().any(|s| match &s.kind {
            // Any open subpath: a combined curve may hold closed ones too.
            ShapeKind::Path { path, .. } => !tracedraw_core::nodes::all_closed(path),
            _ => false,
        });
        if pic_button(ui, Pic::CloseCurve, &tr("toolbar.close_tip"), open, false).clicked() {
            app.close_selected_curves();
        }
    }
    if app.tool == Tool::TwoPointLine {
        // Arcs instead of straight lines, bowed one way or the other.
        sep(ui);
        ui.itoggle(&mut app.line_arc, "toolbar.line_arc")
            .rich_tip(crate::ui::tips::pair("toolbar.line_arc", "toolbar.line_arc_desc"));
        ui.add_enabled_ui(app.line_arc, |ui| {
            ui.itoggle(&mut app.line_arc_flip, "toolbar.line_arc_flip")
                .rich_tip(tr("toolbar.line_arc_flip_desc"))
                .rich_disabled_tip(tr("toolbar.line_arc_flip_desc"));
        });
    }
    if app.tool == Tool::Freehand {
        sep(ui);
        let mut v = app.settings.curves.smoothing.min(100);
        ui.add(crate::ui::Slider::new(&mut v, 0..=100).show_value(true))
            .rich_tip(tr("toolbar.freehand_smoothing"));
        app.settings.curves.smoothing = v;
        // A stroke from the selected curve back to it changes it (#4852).
        ui.itoggle(
            &mut app.settings.curves.freehand_edit_selected,
            "toolbar.freehand_edit_selected",
        )
        .rich_tip(crate::ui::tips::pair(
            "toolbar.freehand_edit_selected",
            "toolbar.freehand_edit_selected_desc",
        ));
        // A line of clicks ends at the second click (#3848, #5787), also
        // in Options > Tools > Curve tools.
        ui.itoggle(
            &mut app.settings.curves.freehand_click_ends,
            "toolbar.freehand_click_ends",
        )
        .rich_tip(crate::ui::tips::pair(
            "toolbar.freehand_click_ends",
            "options.freehand_click_ends_tip",
        ));
    }
    if app.tool == Tool::Pen {
        // Preview mode and automatic adding and deleting of nodes, also in
        // Options > Tools > Curve tools.
        sep(ui);
        let c = &mut app.settings.curves;
        if pic_button(
            ui,
            Pic::PenPreview,
            &tr("toolbar.pen_preview_tip"),
            true,
            c.pen_preview,
        )
        .clicked()
        {
            c.pen_preview = !c.pen_preview;
        }
        if pic_button(
            ui,
            Pic::AutoAddDelete,
            &tr("toolbar.pen_auto_add_delete_tip"),
            true,
            c.pen_auto_add_delete,
        )
        .clicked()
        {
            c.pen_auto_add_delete = !c.pen_auto_add_delete;
        }
    }
    if app.draws_parallel_lines() {
        // Lines drawn alongside each new curve (#3626).
        sep(ui);
        let units = app.units;
        let p = &mut app.settings.curves.parallel;
        ui.itoggle(&mut p.on, "toolbar.parallel_lines")
            .rich_tip(crate::ui::tips::pair(
                "toolbar.parallel_lines",
                "toolbar.parallel_lines_desc",
            ));
        ui.add_enabled_ui(p.on, |ui| {
            dim_labelled(ui, "toolbar.parallel_count", |ui| {
                ui.add(crate::ui::field::NumField::new(&mut p.count).range(1..=10))
            });
            let mut gap = units.from_mm(p.gap);
            if dim_labelled(ui, "toolbar.parallel_gap", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut gap)
                        .speed(0.1)
                        .range(0.01..=1000.0)
                        .suffix(format!(" {}", units.short())),
                )
            })
            .changed()
            {
                p.gap = units.to_mm(gap).max(0.01);
            }
            ui.itoggle(&mut p.both_sides, "toolbar.parallel_both")
                .rich_tip(tr("toolbar.parallel_both_desc"));
        });
    }
    if !selected {
        vsep(ui);
        let hint = if app.tool == Tool::ThreePointCurve {
            tr("toolbar.three_point_hint")
        } else {
            tr("toolbar.curve_finish_hint")
        };
        crate::ui::propbar::bar_hint(ui, hint);
    }
}

fn object_properties(app: &mut App, ui: &mut Ui) {
    // The shape being drawn shows its size even with nothing selected
    // (#4424).
    if app.selection_bounds().is_none() && crate::ui::propbar::drawn_box(app).is_none() {
        page_properties(app, ui);
        return;
    }
    crate::ui::propbar::object_bar(app, ui);
    // The radius of the object's Gaussian Blur, when it has one (#4091).
    crate::blur_bar::blur_part(app, ui);
    // The nudge distances, at hand while objects are moved with the
    // arrow keys (#2608): under "···" unless put on the bar (#4568).
    if crate::ui::propbar::on_bar(app, crate::ui::propbar::MORE_NUDGE) {
        vsep(ui);
        crate::ui::propbar::nudge_part(app, ui);
    }
    crate::ui::propbar::more_button(app, ui);
}

/// The bitmap part of the Pick tool's property bar: the commands of the
/// Bitmaps menu that act on the selected bitmap.
fn bitmap_properties(app: &mut App, ui: &mut Ui) {
    use crate::ui::dialogs::{Dialog, TraceState};
    use crate::ui::tips::keyed;
    if ui
        .ibutton("toolbar.edit_bitmap")
        .rich_tip(keyed("toolbar.edit_bitmap"))
        .clicked()
    {
        app.edit_bitmap_externally();
    }
    // Another picture in its place (#2598).
    if ui
        .ibutton("toolbar.replace_bitmap")
        .rich_tip(keyed("toolbar.replace_bitmap"))
        .clicked()
    {
        app.replace_image();
    }
    if ui
        .ibutton("toolbar.crop_bitmap")
        .rich_tip(keyed("toolbar.crop_bitmap"))
        .clicked()
    {
        app.set_tool(Tool::Crop);
    }
    // The traces in groups, each with its picture and a tip saying
    // what it is for (#5085): the two that trace at once, then one
    // Outline preset for each kind of picture and the Centerline ones.
    // The dialog each opens lists every preset.
    ui.imenu_button("toolbar.trace_bitmap", |ui| {
        if ui
            .ibutton("menu.bitmaps.quick_trace")
            .rich_tip(crate::ui::tips::keyed("menu.bitmaps.quick_trace"))
            .clicked()
        {
            app.quick_trace();
            ui.close();
        }
        if ui
            .ibutton("menu.bitmaps.quick_silhouette_trace")
            .rich_tip(crate::ui::tips::keyed("menu.bitmaps.quick_silhouette_trace"))
            .clicked()
        {
            app.quick_silhouette_trace();
            ui.close();
        }
        let groups: [(&str, &[(&str, crate::trace::Preset)]); 2] = [
            ("menu.bitmaps.outline_trace", &crate::ui::menus::OUTLINE_TRACES),
            (
                "menu.bitmaps.centerline_trace",
                &crate::ui::menus::CENTERLINE_TRACES,
            ),
        ];
        for (title, presets) in groups {
            ui.separator();
            ui.weak(tr(title));
            for (key, preset) in presets {
                if ui.ibutton(key).rich_tip(crate::ui::tips::keyed(key)).clicked() {
                    app.dialog = Dialog::Trace(TraceState::new(*preset, &app.settings.tracing));
                    ui.close();
                }
            }
        }
    })
    .response
    .rich_tip(keyed("toolbar.trace_bitmap"));
    if ui
        .ibutton("menu.bitmaps.straighten_image")
        .rich_tip(keyed("menu.bitmaps.straighten_image"))
        .clicked()
    {
        app.dialog = Dialog::StraightenImage(Default::default());
    }
    if ui
        .ibutton("menu.bitmaps.resample")
        .rich_tip(keyed("menu.bitmaps.resample"))
        .clicked()
    {
        app.open_resample();
    }
    if ui
        .ibutton("menu.bitmaps.remove_background_local")
        .rich_tip(tr("dialog.bg_contiguous_tip"))
        .clicked()
    {
        crate::ui::bitmap_dialogs::open_remove_background(app);
    }
    // AI: greyed until the AI service makes pictures.
    let ready = app.ai_image_ready() && app.ai_source_bitmap().is_some();
    let busy = app.ai_image.busy();
    let tip = app
        .ai_image_tip()
        .unwrap_or_else(|| tr("toolbar.remove_background_tip"));
    if ui
        .add_enabled(
            ready && !busy,
            crate::ui::btn_icons::Ib::new("toolbar.remove_background"),
        )
        .rich_tip(tip.clone())
        .rich_disabled_tip(tip)
        .clicked()
    {
        app.ai_remove_background();
    }
    if busy {
        ui.spinner();
    }
}

/// The point sizes the font size list offers.
pub const TEXT_SIZES: [f64; 22] = [
    6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 40.0,
    48.0, 60.0, 72.0, 96.0, 144.0, 288.0,
];

/// The alignments of the alignment list, with their pictures and names.
const TEXT_ALIGNS: [(tracedraw_core::TextAlign, crate::ui::propbar::Pic, &str); 5] = [
    (
        tracedraw_core::TextAlign::Left,
        crate::ui::propbar::Pic::TextLeft,
        "toolbar.align_left",
    ),
    (
        tracedraw_core::TextAlign::Center,
        crate::ui::propbar::Pic::TextCenter,
        "toolbar.align_center",
    ),
    (
        tracedraw_core::TextAlign::Right,
        crate::ui::propbar::Pic::TextRight,
        "toolbar.align_right",
    ),
    (
        tracedraw_core::TextAlign::Justify,
        crate::ui::propbar::Pic::TextJustify,
        "toolbar.full_justify",
    ),
    // Force Justify, as in the Text panel's alignment row (D#5118).
    (
        tracedraw_core::TextAlign::ForceJustify,
        crate::ui::propbar::Pic::TextForceJustify,
        "docker.align_force_justify",
    ),
];

/// The command id of the text alignment `align` on the property bar, for
/// a shortcut of the user's (#6583). The list's own rows have no button
/// of their own, so the Commands page lists these always.
pub fn text_align_command(align: tracedraw_core::TextAlign) -> String {
    format!("{}align.{align:?}", crate::ui::propbar::BAR_COMMAND)
}

/// The text alignments' command ids and names, as the Commands page lists
/// them (#6583).
pub fn text_align_commands() -> Vec<(String, String)> {
    TEXT_ALIGNS
        .iter()
        .map(|(a, _, key)| (text_align_command(*a), tr(key)))
        .collect()
}

/// The name of `id` when it is a text alignment's command.
pub fn text_align_command_name(id: &str) -> Option<String> {
    text_align_commands()
        .into_iter()
        .find(|(c, _)| c == id)
        .map(|(_, n)| n)
}

/// The text part of the property bar: the font list, the size list, bold,
/// italic and underline, the alignment list, bullets and drop cap (for
/// paragraph text), the Text docker and Edit Text.
fn text_properties(app: &mut App, ui: &mut Ui) {
    use crate::ui::propbar::{pic_button, Pic};
    // With no text to change the bar shows the font and size of new text,
    // not those of the text selected last (#449).
    if !app.has_text_target() && app.live_font.is_none() {
        app.text_font = app.text_default_font.clone();
        app.text_size_pt = app.text_default_size;
        app.bar_to_new_text_style();
    }
    let mut changed = crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("toolbar.font"), |ui| {
        crate::ui::font_list::text_font_list(app, ui, "propbar_font", 180.0)
    });
    changed |= text_size_list(app, ui);
    // The axes of a variable font, beside its size (#870).
    crate::ui::text_docker::font_axes_button(app, ui, "propbar");
    // A wrapping bar may start a row after the font (#4566).
    crate::ui::overflow::bar_break(ui);
    for (on, label, key) in [
        (
            app.text_bold,
            egui::RichText::new("B").strong(),
            "toolbar.bold",
        ),
        (
            app.text_italic,
            egui::RichText::new("I").italics(),
            "toolbar.italic",
        ),
        (
            app.text_underline,
            egui::RichText::new("U").underline(),
            "toolbar.underline",
        ),
        // Beside Underline (#1022).
        (
            app.text_strikethrough,
            egui::RichText::new("S").strikethrough(),
            "toolbar.strikethrough",
        ),
    ] {
        if ui
            .add_sized([22.0, 22.0], egui::Button::selectable(on, label.size(14.0)))
            .rich_tip(tr(key))
            .clicked()
        {
            let style = match key {
                "toolbar.bold" => Some((!app.text_bold, app.text_italic)),
                "toolbar.italic" => Some((app.text_bold, !app.text_italic)),
                _ => None,
            };
            // With no text to change, bold or italic would be those of
            // new text: asked first, as for the font and size (#2346).
            if let Some(style) = style.filter(|_| !app.has_text_target()) {
                app.dialog = crate::ui::dialogs::Dialog::TextDefaults {
                    font: None,
                    style: Some(style),
                    size: None,
                };
                continue;
            }
            match key {
                "toolbar.bold" => app.text_bold = !app.text_bold,
                "toolbar.italic" => app.text_italic = !app.text_italic,
                "toolbar.strikethrough" => app.text_strikethrough = !app.text_strikethrough,
                _ => app.text_underline = !app.text_underline,
            }
            changed = true;
        }
    }
    vsep(ui);
    if text_align_list(app, ui) {
        let a = app.text_align;
        if app.has_text_target() {
            app.apply_text_align(a);
        } else {
            // The alignment of new text: set on the bar with nothing to
            // align (#2346).
            app.text_default_align = a;
        }
    }
    // Curve Text: with artistic text selected, a curve for it (circle,
    // arch, bowl, wave) with no path to draw.
    if let Some(curve) = app.text_curve() {
        curve_text_button(app, ui, curve);
    }
    // The vertical alignment in the frame, beside the alignment, for
    // paragraph text (#3543): the Text docker's list, nearer at hand.
    text_vertical_align_list(app, ui);
    // Horizontal or vertical text, offered with a CJK interface language
    // or for text in those scripts (#257).
    if app.vertical_text_offered() {
        let on = app.vertical_text_on();
        if pic_button(
            ui,
            Pic::TextHorizontal,
            &tr("toolbar.text_horizontal"),
            true,
            !on,
        )
        .clicked()
            && on
        {
            app.set_vertical_text(false);
        }
        if pic_button(
            ui,
            Pic::TextVertical,
            &tr("toolbar.text_vertical"),
            true,
            on,
        )
        .clicked()
            && !on
        {
            app.set_vertical_text(true);
        }
        // The order of the columns of vertical text (#1986).
        if let Some(cols) = app.vertical_columns() {
            use tracedraw_core::VerticalColumns as C;
            for (value, label, key) in [
                (C::RightToLeft, "\u{25C0}", "toolbar.columns_right_to_left"),
                (C::LeftToRight, "\u{25B6}", "toolbar.columns_left_to_right"),
            ] {
                if ui
                    .add_sized(
                        [22.0, 22.0],
                        egui::Button::selectable(
                            cols == value,
                            egui::RichText::new(label).size(14.0),
                        ),
                    )
                    .rich_tip(crate::ui::tips::keyed(key))
                    .clicked()
                    && cols != value
                {
                    app.set_vertical_columns(value);
                }
            }
        }
    }
    vsep(ui);
    // The docker's character and paragraph settings, the buttons that
    // open the text dialogs and the "+" that shows or hides each (#1822).
    crate::ui::text_bar::optional_part(app, ui);
    if changed {
        app.apply_text_style();
    }
}

/// The little picture of curve `k` (straight with `None`) in `r`.
fn curve_picture(p: &egui::Painter, r: egui::Rect, k: Option<tracedraw_core::CurvePreset>, c: egui::Color32) {
    use tracedraw_core::CurvePreset as K;
    let s = egui::Stroke::new(1.4, c);
    let r = r.shrink(4.0);
    let pts: Vec<egui::Pos2> = (0..=24)
        .map(|i| {
            let t = i as f32 / 24.0;
            match k {
                Some(K::Circle) => {
                    let a = std::f32::consts::TAU * t;
                    r.center() + Vec2::new(a.cos(), a.sin()) * r.width().min(r.height()) / 2.0
                }
                Some(K::ArcUp) | Some(K::ArcDown) => {
                    let x = r.left() + r.width() * t;
                    let bump = (std::f32::consts::PI * t).sin() * r.height() * 0.7;
                    let y = if k == Some(K::ArcUp) {
                        r.bottom() - bump
                    } else {
                        r.top() + bump
                    };
                    egui::pos2(x, y)
                }
                Some(K::Wave) => egui::pos2(
                    r.left() + r.width() * t,
                    r.center().y - (std::f32::consts::TAU * t).sin() * r.height() * 0.35,
                ),
                None => egui::pos2(r.left() + r.width() * t, r.center().y),
            }
        })
        .collect();
    p.add(egui::Shape::line(pts, s));
}

/// The text bar's Curve Text button: its curve's picture; a click lists
/// the curves, straight first.
fn curve_text_button(app: &mut App, ui: &mut Ui, curve: Option<tracedraw_core::CurvePreset>) {
    let resp = ui
        .add_sized([22.0, 22.0], egui::Button::selectable(curve.is_some(), ""))
        .rich_tip(crate::ui::tips::keyed("toolbar.curve_text"));
    curve_picture(ui.painter(), resp.rect, curve.or(Some(tracedraw_core::CurvePreset::ArcUp)), Tokens::text());
    egui::Popup::menu(&resp)
        .id(egui::Id::new("curve_text_menu"))
        .show(|ui| {
            let mut pick = None;
            for k in std::iter::once(None).chain(tracedraw_core::CurvePreset::ALL.map(Some)) {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::hover());
                    curve_picture(ui.painter(), rect, k, Tokens::text());
                    if ui
                        .selectable_label(curve == k, tr(crate::text_curve::preset_key(k)))
                        .clicked()
                    {
                        pick = Some(k);
                    }
                });
            }
            if let Some(k) = pick {
                app.set_text_curve(k);
                ui.close();
            }
        });
}

/// The transparency settings of the Transparency tool's bar: the kind
/// (none, uniform, fountain, pattern, texture), the amount or the
/// fountain's angle and kind, the merge mode and what it applies to, in
/// one row; a change applies to the selection.
pub fn transparency_part(app: &mut App, ui: &mut Ui) {
    transparency_controls(app, ui, false);
}

/// The same settings for the Properties docker, in rows that keep to the
/// docker's width: the kind and what it applies to, then the amount (or
/// the fountain's angle and kind), then the merge mode.
pub fn transparency_section(app: &mut App, ui: &mut Ui) {
    ui.vertical(|ui| crate::ui::transparency_docker::section(app, ui));
}

/// The transparency merge mode list (property bar and Properties
/// docker): pointing at a mode in the open list shows it on the selection
/// at once, leaving the list unchosen puts the mode back; with the box
/// focused and the list closed, Up and Down step through the modes and
/// apply each (#4469). A choice sets `set.merge` and `field`.
pub(crate) fn merge_mode_list(
    app: &mut App,
    ui: &mut Ui,
    salt: &str,
    width: f32,
    set: &mut crate::effects_ui::TransparencySettings,
    shown: bool,
    field: &mut Option<crate::mixed::TransparencyField>,
) -> egui::Response {
    use tracedraw_core::live::MergeMode;
    let id = ui.make_persistent_id(salt);
    let open = egui::ComboBox::is_open(ui.ctx(), id);
    // The mode in use, not the one previewed.
    let current = app.live_merge.map_or(set.merge, |(_, saved, _)| saved);
    if !open && ui.memory(|m| m.has_focus(id)) {
        let step = ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                1
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                -1
            } else {
                0
            }
        });
        if step != 0 {
            let all = MergeMode::ALL;
            let at = all.iter().position(|m| *m == current).unwrap_or(0) as i32;
            let to = (at + step).clamp(0, all.len() as i32 - 1) as usize;
            if all[to] != current || !shown {
                app.end_merge_preview();
                set.merge = all[to];
                *field = Some(crate::mixed::TransparencyField::Merge);
            }
        }
    }
    let mut pointed = None;
    let mut chosen = None;
    let ir = crate::ui::keynav::ComboBox::from_id_salt(salt)
        .selected_text(if shown {
            current.name().to_string()
        } else {
            String::new()
        })
        .width(width)
        .show_ui(ui, |ui| {
            for m in MergeMode::ALL {
                let r = ui.selectable_label(shown && current == m, m.name());
                if r.hovered() || r.has_focus() {
                    pointed = Some(m);
                }
                if r.clicked() {
                    chosen = Some(m);
                }
            }
        });
    if let Some(m) = chosen {
        app.end_merge_preview();
        set.merge = m;
        *field = Some(crate::mixed::TransparencyField::Merge);
    } else if ir.inner.is_some() {
        app.preview_merge(id, pointed);
    } else if app.live_merge.is_some_and(|(_, _, by)| by == id) {
        app.end_merge_preview();
    }
    ir.response
}

/// See [`transparency_state`].
pub(crate) type TransparencyState = (
    crate::effects_ui::TransparencySettings,
    Option<usize>,
    Vec<crate::mixed::TransparencyField>,
    bool,
);

/// What the Transparency part shows: the settings of the first selected
/// object (the defaults with nothing selected), its kind as
/// [`crate::mixed::ShapeTransparency::kind`] (`None` when the selection's
/// kinds differ), the settings that differ across the selection, and
/// whether anything is selected. A change sends only the changed setting
/// to each object.
///
/// While a merge mode is previewed, what it showed before the preview:
/// an object with no transparency previewed in another mode showed
/// Uniform, the bar widened and moved the list out from under the
/// pointer, and the preview went on and off (#5181).
pub(crate) fn transparency_state(app: &App) -> TransparencyState {
    use crate::mixed::{transparency_mixed, TransparencyField as F};
    if app.live_merge.is_some() {
        if let Some(was) = &app.live_merge_was {
            return was.clone();
        }
    }
    let ts = app.selection_transparency();
    let mixed = transparency_mixed(&ts);
    let has_selection = !ts.is_empty();
    let (set, current) = match ts.first() {
        Some(t) => {
            let mut set = app.transparency_default.clone();
            if t.kind >= 1 {
                set.kind = (t.kind - 1) as u8;
            }
            if t.kind == 1 {
                set.amount = t.amount.round();
            }
            if let Some(m) = &t.mask {
                set.mask = m.clone();
            }
            if t.kind >= 1 {
                set.merge = t.merge;
                set.target = t.target;
            }
            (set, (!mixed.contains(&F::Kind)).then_some(t.kind))
        }
        None => (app.transparency_default.clone(), Some(0)),
    };
    (set, current, mixed, has_selection)
}

/// `f` in a row of its own when `stacked`, else straight in `ui`.
fn part_row(ui: &mut Ui, stacked: bool, f: impl FnOnce(&mut Ui)) {
    if stacked {
        ui.horizontal(f);
    } else {
        f(ui);
    }
}

/// Like `part_row`, but the docker stacks the controls in a column, so a
/// slider takes the panel's width with its label above, as the Fill
/// section's angle and edge pad do.
fn part_column(ui: &mut Ui, stacked: bool, f: impl FnOnce(&mut Ui)) {
    if stacked {
        ui.vertical(f);
    } else {
        f(ui);
    }
}

fn transparency_controls(app: &mut App, ui: &mut Ui, stacked: bool) {
    use crate::mixed::TransparencyField as F;
    let kinds = [
        tr("transparency.none"),
        tr("transparency.uniform"),
        tr("transparency.fountain"),
        tr("transparency.pattern"),
        tr("transparency.texture"),
    ];
    let (mut set, current, mixed, has_selection) = transparency_state(app);
    // The Transparency tool in its Uniform way, with nothing selected:
    // the bar shows the amount the next click gives, ready to change.
    let uniform_next =
        !stacked && !has_selection && app.tool == crate::tools::Tool::Transparency
            && app.transparency_uniform_mode;
    if uniform_next {
        set.set_kind(0);
    }
    let current = if uniform_next { Some(1) } else { current };
    // The gradient node whose transparency the bar shows: the one picked
    // on the object with the Transparency tool, else the first (#2737).
    let picked_node = if app.tool == crate::tools::Tool::Transparency {
        app.fill_node.unwrap_or(0)
    } else {
        0
    };
    let mut field = None;
    let targets = [
        tr("transparency.target_fill"),
        tr("transparency.target_outline"),
        tr("transparency.target_all"),
    ];
    let target_shown = !mixed.contains(&F::Target);
    let target_list =
        |ui: &mut Ui, set: &mut crate::effects_ui::TransparencySettings, field: &mut Option<F>| {
            crate::ui::keynav::ComboBox::from_id_salt("transparency_target")
                .selected_text(if target_shown {
                    targets[(set.target as usize).min(2)].clone()
                } else {
                    String::new()
                })
                .width(80.0)
                .show_ui(ui, |ui| {
                    for (i, t) in targets.iter().enumerate() {
                        if ui
                            .selectable_label(target_shown && set.target as usize == i, t)
                            .clicked()
                        {
                            set.target = i as u8;
                            *field = Some(F::Target);
                        }
                    }
                })
                .response
                .rich_tip(crate::ui::tips::keyed("toolbar.transparency_target"));
        };
    part_row(ui, stacked, |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("transparency_kind")
            .selected_text(
                current
                    .and_then(|c| kinds.get(c).cloned())
                    .unwrap_or_default(),
            )
            .width(110.0)
            .show_ui(ui, |ui| {
                for (i, k) in kinds.iter().enumerate() {
                    if ui.selectable_label(current == Some(i), k).clicked() {
                        if i == 0 {
                            app.clear_transparency();
                        } else {
                            set.set_kind((i - 1) as u8);
                            field = Some(F::Kind);
                        }
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("toolbar.transparency_kind"));
        // In the docker, what it applies to goes beside the kind.
        if stacked {
            target_list(ui, &mut set, &mut field);
        }
    });
    part_column(ui, stacked, |ui| {
        let kind_mixed = mixed.contains(&F::Kind);
        if set.kind == 0 && !kind_mixed {
            let amount_mixed = mixed.contains(&F::Amount);
            let mut amount = set.amount;
            let mut slider = crate::ui::Slider::new(&mut amount, 0.0..=100.0)
                .suffix(" %")
                .mixed(amount_mixed);
            if stacked {
                slider = slider.text(tr("docker.transparency_lc"));
            }
            if ui
                .add_enabled(has_selection || uniform_next, slider)
                .rich_tip(crate::ui::tips::keyed("toolbar.transparency_amount"))
                .changed()
            {
                set.amount = amount;
                field = Some(F::Amount);
            }
        } else if set.kind == 1 && !kind_mixed {
            if let Fill::Fountain(f) = &mut set.mask {
                let mut angle = f.angle;
                let angle_mixed = mixed.contains(&F::MaskAngle);
                let resp = if stacked {
                    ui.add(
                        crate::ui::Slider::new(&mut angle, -180.0..=180.0)
                            .text(tr("docker.angle_lc"))
                            .suffix("°")
                            .mixed(angle_mixed),
                    )
                } else {
                    ui.add(
                        crate::ui::field::NumField::new(&mut angle)
                            .suffix("°")
                            .speed(1.0)
                            .mixed(angle_mixed),
                    )
                };
                if resp
                    .rich_tip(crate::ui::tips::pair(
                        "toolbar.angle",
                        "toolbar.fill_angle_desc",
                    ))
                    .changed()
                {
                    f.angle = angle;
                    field = Some(F::MaskAngle);
                }
                let kinds: Vec<_> = tracedraw_core::style::FountainKind::ALL
                    .into_iter()
                    .filter(|k| *k != tracedraw_core::style::FountainKind::Points)
                    .map(|k| (k, crate::ui::dockers::fountain_kind_key(k)))
                    .collect();
                let kind_shown = !mixed.contains(&F::MaskKind);
                let name = kinds
                    .iter()
                    .find(|(k, _)| kind_shown && *k == f.kind)
                    .map(|(_, n)| tr(n))
                    .unwrap_or_default();
                crate::ui::keynav::ComboBox::from_id_salt("transparency_fountain_kind")
                    .selected_text(name)
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        for (k, n) in kinds {
                            if ui
                                .selectable_label(kind_shown && f.kind == k, tr(n))
                                .clicked()
                            {
                                crate::mixed::set_mask_kind(f, k);
                                field = Some(F::MaskKind);
                            }
                        }
                    })
                    .response
                    .rich_tip(crate::ui::tips::keyed("toolbar.transparency_fountain_kind"));
                // The picked node's transparency (#2737: the gradient's
                // opacity could only be changed in the docker).
                let n = f.stops.len();
                if let Some(stop) = f.stops.get_mut(picked_node.min(n.saturating_sub(1))) {
                    let mut t =
                        crate::ui::transparency_docker::gray_transparency(stop.color).round();
                    let stops_mixed = mixed.contains(&F::MaskStops);
                    let resp = dim_labelled(ui, "toolbar.node_transparency", |ui| {
                        ui.add_enabled(
                            has_selection,
                            crate::ui::field::NumField::new(&mut t)
                                .speed(1.0)
                                .range(0.0..=100.0)
                                .suffix(" %")
                                .mixed(stops_mixed),
                        )
                    });
                    if resp.changed() {
                        stop.color = crate::ui::transparency_docker::transparency_gray(t);
                        field = Some(F::MaskStops);
                    }
                }
            }
        }
    });
    part_row(ui, stacked, |ui| {
        if !stacked {
            vsep(ui);
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr("transparency.merge_mode"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            )
            .extend(),
        );
        let merge_shown = !mixed.contains(&F::Merge);
        merge_mode_list(app, ui, "transparency_merge", 100.0, &mut set, merge_shown, &mut field)
            .rich_tip(crate::ui::tips::keyed("transparency.merge_mode"));
        if !stacked {
            target_list(ui, &mut set, &mut field);
        }
    });
    if let Some(f) = field {
        app.remember_transparency(&set, has_selection);
        if has_selection {
            app.patch_transparency(&set, &[f]);
        }
    }
    // Clear Transparency, as a button of its own beside the settings
    // (#1338).
    part_row(ui, stacked, |ui| {
        if !stacked {
            vsep(ui);
        }
        if ui
            .add_enabled(
                app.can_clear_transparency(),
                crate::ui::btn_icons::Ib::new("toolbar.clear_transparency"),
            )
            .rich_tip(crate::ui::tips::keyed("toolbar.clear_transparency"))
            .clicked()
        {
            app.clear_transparency();
        }
    });
}

/// The font size: a field and an arrow dropping the usual sizes.
pub(crate) fn text_size_list(app: &mut App, ui: &mut Ui) -> bool {
    // Shown and typed in the text units (points at first, #529); kept in
    // points.
    let u = app.text_units();
    // With Size by Capital Height, the height of the capitals (#4419).
    let mut shown_size = u.from_pt(app.shown_text_size_pt(app.text_size_pt));
    let mut picked: Option<f64> = None;
    let ctx = ui.ctx().clone();
    let popup_id = ui.make_persistent_id("text_size_list");
    let tip = crate::ui::tips::keyed("toolbar.font_size");
    let inner = crate::ui::tips::tip_over(ui, tip, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let field = ui.add(
                crate::ui::field::NumField::new(&mut shown_size)
                    .speed(u.from_pt(0.5))
                    .range(u.from_pt(1.0)..=u.from_pt(3000.0))
                    .max_decimals(if u == crate::app::Units::Points { 1 } else { 3 })
                    .unit_mm(u.mm())
                    .suffix(format!(" {}", u.short()))
                    .width(62.0),
            );
            let (arrow_rect, arrow) =
                ui.allocate_exact_size(egui::vec2(16.0, field.rect.height()), egui::Sense::click());
            if arrow.hovered() {
                ui.painter()
                    .rect_filled(arrow_rect.shrink(1.0), 1.0, Tokens::tool_hover());
            }
            let c = arrow_rect.center();
            ui.painter().add(egui::epaint::PathShape::convex_polygon(
                vec![
                    c + egui::vec2(-4.0, -2.0),
                    c + egui::vec2(4.0, -2.0),
                    c + egui::vec2(0.0, 3.0),
                ],
                Tokens::icon(),
                egui::Stroke::NONE,
            ));
            if arrow.clicked() {
                egui::Popup::toggle_id(&ctx, popup_id);
            }
            crate::ui::keynav::list_button_keys(&ctx, &arrow, popup_id);
            let anchor = field.rect.union(arrow_rect);
            (field, anchor)
        })
    });
    let (field, anchor) = inner.inner;
    let size = app.text_size_from_shown_pt(u.to_pt(shown_size));
    let current = app.text_settings_shown().3;
    // The size last under the pointer while the list is open: the text
    // shows it (#370).
    let hover_id = popup_id.with("hovered");
    let mut hovered: Option<f64> = ctx.data(|d| d.get_temp(hover_id));
    let shown = egui::Popup::new(popup_id, ctx.clone(), anchor, ui.layer_id())
        .open_memory(None)
        .width(anchor.width())
        .show(|ui| {
            // A size and its unit on one row (#2651).
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for s in TEXT_SIZES {
                        let label = format!(
                            "{} {}",
                            crate::ui::field::format_number(
                                u.from_pt(app.shown_text_size_pt(s)),
                                false,
                                0,
                                Some(2)
                            ),
                            u.short()
                        );
                        let r = ui.selectable_label((current - s).abs() < 1e-6, label);
                        if r.clicked() {
                            picked = Some(s);
                        }
                        if r.hovered() {
                            hovered = Some(s);
                        }
                    }
                    crate::ui::keynav::scroll_into_view(ui);
                });
        });
    if shown.is_none() {
        hovered = None;
    }
    ctx.data_mut(|d| match hovered {
        Some(h) => {
            d.insert_temp(hover_id, h);
        }
        None => d.remove::<f64>(hover_id),
    });
    let owner = format!("{popup_id:?}");
    if picked.is_some() {
        app.end_font_preview();
    } else if let Some(h) = hovered {
        app.preview_text(&owner, Some(crate::ui::font_list::LiveText::Size(h)));
    } else if app.live_font.as_ref().is_some_and(|l| l.owner == owner) {
        app.end_font_preview();
    }
    // With no text to change, the size would be the one of new text:
    // asked first.
    let ask = |app: &mut App, s: f64| {
        // The Enter that applied the size is not the question's OK.
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        app.dialog = crate::ui::dialogs::Dialog::TextDefaults {
            font: None,
            style: None,
            size: Some(s),
        };
    };
    if let Some(s) = picked {
        egui::Popup::close_id(&ctx, popup_id);
        if !app.has_text_target() {
            ask(app, s);
            return false;
        }
        app.text_size_pt = s;
        // A size picked from the list goes to every selected text, also
        // when it is the one the bar showed.
        if let Some(t) = app.text_shown.as_mut() {
            t.size_pt = None;
        }
        return true;
    }
    // The field reports a change once a value is applied (Enter, leaving
    // it, the arrows), not at each keystroke.
    if field.changed() && !app.has_text_target() {
        ask(app, size);
        return false;
    }
    if field.changed() {
        app.text_size_pt = size;
        return true;
    }
    false
}

/// The vertical alignment of paragraph text in its frame (#3543): a
/// button with the alignment's picture dropping Top, Center and Bottom.
/// Shown only while paragraph text is selected or edited.
pub(crate) fn text_vertical_align_list(app: &mut App, ui: &mut Ui) {
    use tracedraw_core::VerticalAlign;
    let Some(current) = app.frame_text_vertical_align() else {
        return;
    };
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(crate::ui::propbar::btn()),
        egui::Sense::click(),
    );
    crate::ui::propbar::frame(ui, rect, resp.hovered(), false);
    crate::ui::text_docker::paint_vertical_align(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(Tokens::prop_icon())),
        current,
        Tokens::icon(),
    );
    let resp = resp.rich_tip(tr("docker.vertical_align"));
    let mut picked = None;
    egui::Popup::menu(&resp)
        .id(egui::Id::new("bar_text_valign"))
        .show(|ui| {
            for (v, key) in [
                (VerticalAlign::Top, "docker.valign_top"),
                (VerticalAlign::Center, "docker.valign_center"),
                (VerticalAlign::Bottom, "docker.valign_bottom"),
            ] {
                if ui.selectable_label(current == v, tr(key)).clicked() {
                    picked = Some(v);
                    ui.close();
                }
            }
        });
    if let Some(v) = picked {
        app.set_frame_text_vertical_align(v);
    }
}

/// The alignment: a button with the alignment's picture dropping the
/// alignments.
pub(crate) fn text_align_list(app: &mut App, ui: &mut Ui) -> bool {
    use crate::ui::propbar::{draw_pic, pic_button, Pic};
    let ctx = ui.ctx().clone();
    let popup_id = ui.make_persistent_id("text_align_list");
    let pic = TEXT_ALIGNS
        .iter()
        .find(|(a, _, _)| *a == app.text_align)
        .map_or(Pic::TextLeft, |(_, p, _)| *p);
    let button = pic_button(ui, pic, &tr("toolbar.text_alignment"), true, false);
    if button.clicked() {
        egui::Popup::toggle_id(&ctx, popup_id);
    }
    crate::ui::keynav::list_button_keys(&ctx, &button, popup_id);
    let mut picked = None;
    // A shortcut of the user's for one of the alignments (#6583); the
    // built-in Ctrl+L, Ctrl+E, Ctrl+R, Ctrl+J and Ctrl+H stay as they are.
    for (align, _, key) in TEXT_ALIGNS {
        if crate::ui::propbar::bar_command_asked(&text_align_command(align), &tr(key), true) {
            picked = Some(align);
        }
    }
    let current = app.text_align;
    egui::Popup::new(popup_id, ctx.clone(), button.rect, ui.layer_id())
        .open_memory(None)
        .width(170.0)
        .show(|ui| {
            for (align, pic, key) in TEXT_ALIGNS {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(170.0, 24.0), egui::Sense::click());
                if align == current {
                    ui.painter().rect_filled(rect, 2.0, Tokens::tool_active());
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 2.0, Tokens::tool_hover());
                }
                draw_pic(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        egui::pos2(rect.left() + 14.0, rect.center().y),
                        egui::vec2(16.0, 16.0),
                    ),
                    pic,
                    Tokens::icon(),
                );
                ui.painter().text(
                    egui::pos2(rect.left() + 30.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    tr(key),
                    egui::FontId::proportional(13.0),
                    Tokens::text(),
                );
                if resp.clicked() {
                    picked = Some(align);
                }
            }
        });
    match picked {
        Some(a) => {
            app.text_align = a;
            egui::Popup::close_id(&ctx, popup_id);
            true
        }
        None => false,
    }
}

fn shape_tool_bar(app: &mut App, ui: &mut Ui) {
    use crate::ui::propbar::{
        on_bar, pic_button, sep, Pic, MORE_NODE_BULGE, MORE_NODE_REFLECT, MORE_NODE_TRANSFORM,
    };
    use tracedraw_core::nodes::NodeType;
    // Rectangles, ellipses and polygons: the Shape tool edits them through
    // their own controls (corners, pie and arc, points), as with their tools.
    let shapes = app.selected_rc();
    // The kind of the object being edited first, so a rectangle still
    // being one reads apart from a curve.
    let kind_label = |ui: &mut Ui, key: &str| {
        ui.label(
            egui::RichText::new(tr(key))
                .strong()
                .color(Tokens::text_dim()),
        );
    };
    if let Some(first) = shapes.first() {
        let key = match first.kind {
            ShapeKind::Rect { .. } => Some("kind.rectangle"),
            ShapeKind::Ellipse { .. } => Some("kind.ellipse"),
            ShapeKind::Polygon { .. } => Some("toolbar.kind_polygon"),
            ShapeKind::Path { .. } => Some("kind.curve"),
            _ => None,
        };
        let same = shapes
            .iter()
            .all(|s| std::mem::discriminant(&s.kind) == std::mem::discriminant(&first.kind));
        if let (Some(key), true) = (key, same) {
            kind_label(ui, key);
            crate::ui::propbar::sep(ui);
        }
    }
    if !shapes.is_empty()
        && shapes.iter().all(|s| {
            matches!(
                s.kind,
                ShapeKind::Rect { .. } | ShapeKind::Ellipse { .. } | ShapeKind::Polygon { .. }
            )
        })
        && crate::ui::propbar::kind_part(app, ui)
    {
        return;
    }
    // Text: the text fields (font, size, weight, alignment and the
    // rest, for the chosen characters or the whole text, #2365), then
    // the chosen characters' offsets and angle.
    if !shapes.is_empty()
        && shapes
            .iter()
            .all(|s| matches!(s.kind, ShapeKind::Text { on_path: None, .. }))
    {
        // The fields show the first chosen character (else the text's
        // first), read again each frame as with the Pick tool: unread,
        // they kept what they showed before, so choosing other
        // characters did not show their format, and a second click on
        // Bold, compared with that stale reading, changed nothing
        // (#2365).
        if let Some(first) = shapes.first() {
            let id = first.id;
            app.sync_text_defaults_from(id);
        }
        text_properties(app, ui);
        crate::ui::propbar::sep(ui);
        crate::ui::propbar::char_offset_part(app, ui);
        crate::ui::propbar::sep(ui);
        crate::ui::propbar::char_width_position_part(app, ui);
        crate::ui::propbar::sep(ui);
        crate::ui::propbar::bar_hint(ui, tr("toolbar.text_nodes_hint"));
        return;
    }
    let has_nodes = !app.node_selection.is_empty();
    let two_nodes = app.node_selection.len() >= 2;
    // A clip frame's curve is its frame, as the Shape tool shows its
    // nodes: the curve buttons work on it too (#5319).
    let has_curve = app
        .shape_tool_shapes()
        .iter()
        .any(|s| matches!(s.kind, ShapeKind::Path { .. }));
    // Selection mode: rectangular or freehand marquee.
    node_selection_mode(app, ui);
    sep(ui);
    let button = |ui: &mut Ui, pic: Pic, tip: &str, enabled: bool, pressed: bool| -> bool {
        pic_button(ui, pic, &tr(tip), enabled, pressed).clicked()
    };
    if button(ui, Pic::AddNode, "toolbar.add_node_tip", has_nodes, false) {
        app.add_node_midpoints();
    }
    if button(
        ui,
        Pic::DeleteNode,
        "toolbar.delete_node_tip",
        has_nodes,
        false,
    ) {
        app.delete_selected_nodes();
    }
    sep(ui);
    if button(
        ui,
        Pic::JoinNodes,
        "toolbar.join_nodes_tip",
        app.node_selection.len() == 2,
        false,
    ) {
        app.join_selected_nodes();
    }
    if button(ui, Pic::BreakCurve, "toolbar.break_tip", has_nodes, false) {
        app.break_selected_nodes();
    }
    sep(ui);
    if button(ui, Pic::ToLine, "toolbar.to_line_tip", has_nodes, false) {
        app.selected_segments_to_line();
    }
    if button(ui, Pic::ToCurve, "toolbar.to_curve_tip", has_nodes, false) {
        app.selected_segments_to_curve();
    }
    // Bulge (#3335): under "···" unless put on the bar (#4568).
    if on_bar(app, MORE_NODE_BULGE) {
        node_bulge_part(app, ui, has_nodes);
    }
    sep(ui);
    let current = app.current_node_type();
    for (ty, pic, tip) in [
        (NodeType::Cusp, Pic::NodeCusp, "toolbar.cusp_tip"),
        (NodeType::Smooth, Pic::NodeSmooth, "toolbar.smooth_tip"),
        (
            NodeType::Symmetrical,
            Pic::NodeSymmetrical,
            "toolbar.symm_tip",
        ),
    ] {
        if button(ui, pic, tip, has_nodes, has_nodes && current == Some(ty)) {
            app.set_selected_node_type(ty);
        }
    }
    sep(ui);
    if button(
        ui,
        Pic::ReverseDirection,
        "toolbar.reverse_tip",
        has_curve,
        false,
    ) {
        app.reverse_selected_curves();
    }
    if button(
        ui,
        Pic::ExtendToClose,
        "toolbar.extend_close_tip",
        two_nodes,
        false,
    ) {
        app.extend_curve_to_close();
    }
    if button(
        ui,
        Pic::ExtractSubpath,
        "toolbar.extract_subpath_tip",
        has_nodes,
        false,
    ) {
        app.extract_subpath();
    }
    if button(ui, Pic::CloseCurve, "toolbar.close_tip", has_curve, false) {
        app.close_selected_curves();
    }
    sep(ui);
    if on_bar(app, MORE_NODE_TRANSFORM) {
        node_transform_part(app, ui, has_curve, two_nodes);
    }
    sep(ui);
    if on_bar(app, MORE_NODE_REFLECT) {
        node_reflect_part(app, ui, has_curve);
    }
    sep(ui);
    if button(
        ui,
        Pic::SelectAllNodes,
        "toolbar.select_all_nodes_tip",
        has_curve,
        false,
    ) {
        app.select_all_nodes();
    }
    sep(ui);
    if button(
        ui,
        Pic::ReduceNodes,
        "toolbar.reduce_nodes_tip",
        has_curve,
        false,
    ) {
        app.reduce_selected_nodes();
    }
    // Curve smoothness: removes nodes from the curves as they were at
    // its first change, in one undo step; it keeps its value until
    // something else changes (#1326).
    app.forget_smoothing_if_stale();
    let mut v = app.curve_smoothness;
    let r = ui
        .add_enabled(
            has_curve,
            crate::ui::Slider::new(&mut v, 0.0..=100.0)
                .show_value(true)
                .integer(),
        )
        .rich_tip(tr("toolbar.curve_smoothness"));
    if r.changed() {
        app.set_curve_smoothness(v);
    }
    // The corners' rounding, as the corner widgets set it by dragging
    // (#2057): the chosen rings' radius, or every corner's with none
    // chosen; the button makes them sharp again.
    if let Some((radius, mixed)) = app.corner_rounding() {
        sep(ui);
        // The kind of corner the radius makes (#1147), as the Corners
        // docker cuts them.
        use crate::corners::CornerOp;
        for (op, pic, key) in [
            (CornerOp::Fillet, Pic::CornerRound, "toolbar.corner_round"),
            (
                CornerOp::Scallop,
                Pic::CornerScallop,
                "toolbar.corner_scallop",
            ),
            (
                CornerOp::Chamfer,
                Pic::CornerChamfer,
                "toolbar.corner_chamfer",
            ),
        ] {
            if pic_button(ui, pic, &tr(key), true, app.corner_bar_op == op).clicked() {
                app.set_corner_op(op);
            }
        }
        let mut set = None;
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::keyed("toolbar.corner_rounding"),
            |ui| {
                let size = Tokens::prop_icon();
                let (spot, _) =
                    ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                crate::ui::propbar::draw_pic(ui.painter(), spot, Pic::CornerRound, Tokens::icon());
                set = crate::ui::propbar::distance_mixed(ui, app, radius, 72.0, mixed);
            },
        );
        if button(
            ui,
            Pic::CornerClear,
            "toolbar.clear_rounding",
            mixed || radius > 0.0,
            false,
        ) {
            set = Some(0.0);
        }
        if let Some(r) = set {
            app.set_corner_rounding(r);
        }
    }
    if !has_curve && !app.selection.is_empty() {
        sep(ui);
        if pic_button(
            ui,
            Pic::ToCurves,
            &crate::shortcuts::shown_in(format!(
                "{} (Ctrl+Q)",
                tr("menu.object.convert_to_curves")
            )),
            app.can_convert_to_curves(),
            false,
        )
        .clicked()
        {
            app.convert_to_curves();
        }
        crate::ui::propbar::bar_hint(ui, tr("toolbar.convert_to_curves_hint"));
    }
    crate::ui::propbar::more_menu(
        app,
        ui,
        "shape_tool",
        &[
            (MORE_NODE_BULGE, "toolbar.segment_bulge", true),
            (MORE_NODE_TRANSFORM, "toolbar.node_transform_group", true),
            (MORE_NODE_REFLECT, "toolbar.node_reflect_group", true),
        ],
        |app, ui, id| {
            ui.horizontal(|ui| match id {
                MORE_NODE_BULGE => node_bulge_part(app, ui, has_nodes),
                MORE_NODE_TRANSFORM => node_transform_part(app, ui, has_curve, two_nodes),
                _ => node_reflect_part(app, ui, has_curve),
            });
        },
    );
}

/// The Shape tool's bulge (#3335): the chosen segments bow into arcs by
/// a percentage, on any curve, as a rectangle's Edge Bulge bows its sides.
fn node_bulge_part(app: &mut App, ui: &mut Ui, has_nodes: bool) {
    dim_labelled(ui, "toolbar.segment_bulge", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut app.segment_bulge)
                .range(-100.0..=100.0)
                .suffix(" %"),
        )
    });
    if ui
        .add_enabled(has_nodes, crate::ui::btn_icons::Ib::new("toolbar.apply_bulge"))
        .rich_tip(crate::ui::tips::keyed("toolbar.apply_bulge"))
        .rich_disabled_tip(crate::ui::tips::keyed("toolbar.apply_bulge"))
        .clicked()
    {
        app.bulge_selected_segments();
    }
}

/// The Shape tool's Stretch and Scale, Rotate and Skew, and Align Nodes.
fn node_transform_part(app: &mut App, ui: &mut Ui, has_curve: bool, two_nodes: bool) {
    use crate::node_edit::NodeTransformMode;
    use crate::ui::propbar::{pic_button, Pic};
    let button = |ui: &mut Ui, pic: Pic, tip: &str, enabled: bool, pressed: bool| -> bool {
        pic_button(ui, pic, &tr(tip), enabled, pressed).clicked()
    };
    for (mode, pic, tip) in [
        (
            NodeTransformMode::StretchScale,
            Pic::StretchNodes,
            "toolbar.stretch_nodes_tip",
        ),
        (
            NodeTransformMode::RotateSkew,
            Pic::RotateNodes,
            "toolbar.rotate_nodes_tip",
        ),
    ] {
        let on = app.node_transform == mode;
        if button(ui, pic, tip, has_curve, on) {
            app.node_transform = if on { NodeTransformMode::None } else { mode };
        }
    }
    if button(
        ui,
        Pic::AlignNodes,
        "toolbar.align_nodes_tip",
        two_nodes,
        false,
    ) {
        app.dialog = crate::ui::dialogs::Dialog::NodeAlign {
            horizontal: true,
            vertical: true,
        };
    }
}

/// The Shape tool's Reflect Horizontally and Vertically, and Elastic.
fn node_reflect_part(app: &mut App, ui: &mut Ui, has_curve: bool) {
    use crate::ui::propbar::{pic_button, Pic};
    let button = |ui: &mut Ui, pic: Pic, tip: &str, enabled: bool, pressed: bool| -> bool {
        pic_button(ui, pic, &tr(tip), enabled, pressed).clicked()
    };
    let (rh, rv) = app.reflect_nodes;
    if button(ui, Pic::ReflectH, "toolbar.reflect_h_tip", has_curve, rh) {
        app.reflect_nodes.0 = !rh;
    }
    if button(ui, Pic::ReflectV, "toolbar.reflect_v_tip", has_curve, rv) {
        app.reflect_nodes.1 = !rv;
    }
    if button(
        ui,
        Pic::Elastic,
        "toolbar.elastic_tip",
        has_curve,
        app.elastic_mode,
    ) {
        app.elastic_mode = !app.elastic_mode;
    }
}

/// Interactive Fill property bar: fill type, then the fields of that type
/// (colour; fountain kind, start and end colours, angle, edge pad). With a
/// selection the fields edit it; otherwise they set the default fill.
fn interactive_fill_bar(app: &mut App, ui: &mut Ui, shapes: &[tracedraw_core::document::Shape]) {
    use tracedraw_core::patch::FillField;
    use tracedraw_core::style::FountainKind;
    // The first object's fill; values that differ across the selection
    // show as mixed, and a change goes only into what was changed.
    let base = app.first_paint_target();
    let old = base
        .as_ref()
        .map(|s| s.fill.clone())
        .unwrap_or_else(|| app.default_fill());
    let mix = if shapes.is_empty() {
        tracedraw_core::patch::FillMix::default()
    } else {
        app.selection_fill_mix()
    };
    let mut fill = old.clone();
    let kind = tracedraw_core::patch::fill_kind(&fill);
    let shown_kind = (!mix.kind).then_some(kind);
    let mut touched: Vec<FillField> = Vec::new();
    let mut changed = false;
    // The colour node picked on the canvas, for one object; an edit of it
    // (colour, opacity, position) goes in after the bar.
    let picked_node = (shapes.len() == 1)
        .then(|| app.selected_fill_node().map(|(_, i)| i))
        .flatten();
    type NodeEdit = (
        usize,
        Option<tracedraw_core::Color>,
        Option<f32>,
        Option<f64>,
    );
    let mut node_edit: Option<NodeEdit> = None;
    // Colour points (#3947): the chosen point and its spread; an edit of
    // the spread, or Delete Point, goes in after the bar.
    let chosen_point = (shapes.len() == 1)
        .then(|| app.selected_color_point())
        .flatten();
    let point_spread = app.color_point_spread();
    let mut spread_edit: Option<f64> = None;
    let mut delete_point = false;
    let mut reverse_gradient = false;
    for (i, key) in [
        "docker.fill_none",
        "docker.fill_uniform",
        "docker.fill_fountain",
        "docker.fill_pattern",
        "docker.fill_texture",
        "docker.fill_mesh",
        "docker.fill_procedural",
    ]
    .iter()
    .enumerate()
    {
        let clicked = ui
            .iselectable(shown_kind == Some(i), key)
            .rich_tip(crate::ui::tips::keyed(key))
            .clicked();
        if clicked && kind == i && mix.kind {
            // The first object's type, picked for objects of other types.
            touched.push(FillField::All);
            changed = true;
        }
        if clicked && kind != i {
            let base = fill
                .preview_color()
                .unwrap_or(app.doc().metadata.primary_color_mode.gray(20.0));
            fill = match i {
                0 => Fill::None,
                1 => Fill::Solid(base),
                2 => Fill::linear(base, tracedraw_core::Color::WHITE, 0.0),
                3 => Fill::Pattern(tracedraw_core::Pattern::TwoColor {
                    tile: tracedraw_core::style::PatternTile::Checker,
                    front: base,
                    back: tracedraw_core::Color::WHITE,
                    size_mm: 10.0,
                    placement: tracedraw_core::style::PatternPlacement::with_object(),
                }),
                4 => Fill::Texture(tracedraw_core::style::Texture {
                    kind: tracedraw_core::style::TextureKind::Clouds,
                    color_a: base,
                    color_b: tracedraw_core::Color::WHITE,
                    scale: 20.0,
                    seed: 1,
                }),
                5 => Fill::Mesh(tracedraw_core::Mesh::new(
                    shapes
                        .first()
                        .map(|s| s.bounds())
                        .unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0)),
                    2,
                    2,
                    base,
                )),
                _ => Fill::Procedural(tracedraw_core::Procedural::new(
                    tracedraw_core::ProceduralPattern::Octagons,
                    base,
                )),
            };
            changed = true;
        }
    }
    vsep(ui);
    // The same picker as everywhere (the colour's own model, a Model
    // list), not a plain RGB one (#442).
    let color_button = |ui: &mut Ui, c: &mut tracedraw_core::Color, mixed: bool| -> bool {
        let at = ui.cursor().min;
        let changed = crate::ui::color_picker::color_button(ui, c);
        if mixed {
            crate::ui::field::mixed_swatch(
                ui,
                egui::Rect::from_min_size(at, egui::vec2(40.0, 18.0)),
            );
        }
        changed
    };
    // A setting the user set; when it was mixed it applies to every
    // object even if it equals the value shown.
    let mut set = |field: FillField, changed: &mut bool| {
        *changed = true;
        if mix.has(field) {
            touched.push(field);
        }
    };
    match &mut fill {
        _ if mix.kind => {
            crate::ui::field::mixed_note(ui);
        }
        Fill::Solid(c) => {
            ui.label(
                egui::RichText::new(tr("docker.colour"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
            if color_button(ui, c, mix.has(FillField::All)) {
                set(FillField::All, &mut changed);
            }
        }
        Fill::Fountain(f) => {
            let kind_shown = !mix.has(FillField::FountainKind);
            for k in FountainKind::ALL {
                let key = crate::ui::dockers::fountain_kind_key(k);
                if ui
                    .iselectable(kind_shown && f.kind == k, key)
                    .rich_tip(crate::ui::tips::keyed(key))
                    .clicked()
                    && (f.kind != k || !kind_shown)
                {
                    f.kind = k;
                    set(FillField::FountainKind, &mut changed);
                }
            }
            vsep(ui);
            if f.kind == FountainKind::Points && !mix.has(FillField::FountainKind) {
                // Colour points, grouped: the chosen point's colour,
                // transparency and spread, then Delete Point; the angle
                // and the edge pad, which these do not use, are not shown
                // (#3947).
                match chosen_point.filter(|(_, i)| *i < f.stops.len()) {
                    Some((_, i)) => {
                        let st = f.stops[i];
                        ui.label(
                            egui::RichText::new(tr("toolbar.color_point"))
                                .color(Tokens::text_dim())
                                .size(11.0),
                        );
                        let mut c = st.color;
                        if crate::ui::color_picker::color_button(ui, &mut c) {
                            node_edit = Some((i, Some(c), None, None));
                        }
                        let mut tr_pct = ((1.0 - st.opacity) * 100.0).round() as f64;
                        if dim_labelled(ui, "toolbar.node_transparency", |ui| {
                            ui.add(
                                crate::ui::field::NumField::new(&mut tr_pct)
                                    .speed(1.0)
                                    .range(0.0..=100.0)
                                    .suffix(" %"),
                            )
                        })
                        .changed()
                        {
                            node_edit = Some((i, None, Some(1.0 - tr_pct as f32 / 100.0), None));
                        }
                        let mut pct = point_spread.unwrap_or(1.0) * 100.0;
                        if dim_labelled_as(ui, "toolbar.point_spread", "toolbar.point_spread_tip", |ui| {
                            ui.add(
                                crate::ui::field::NumField::new(&mut pct)
                                    .speed(1.0)
                                    .range(
                                        tracedraw_core::style::Fountain::MIN_SPREAD * 100.0
                                            ..=tracedraw_core::style::Fountain::MAX_SPREAD * 100.0,
                                    )
                                    .fixed_decimals(0)
                                    .suffix(" %"),
                            )
                        })
                        .changed()
                        {
                            spread_edit = Some(pct / 100.0);
                        }
                        vsep(ui);
                        if ui
                            .ibutton("toolbar.delete_color_point")
                            .rich_tip(crate::ui::tips::pair(
                                "toolbar.delete_color_point",
                                "toolbar.delete_color_point_tip",
                            ))
                            .clicked()
                        {
                            delete_point = true;
                        }
                    }
                    None => {
                        crate::ui::propbar::bar_hint(ui, tr("toolbar.color_points_hint"));
                    }
                }
            } else if let Some(i) = picked_node.filter(|i| *i < f.stops.len()) {
                // The picked node: its colour, transparency and place on
                // the line (the start and the end stay at the ends).
                let n = f.stops.len();
                let st = f.stops[i];
                let mut c = st.color;
                if crate::ui::color_picker::color_button(ui, &mut c) {
                    node_edit = Some((i, Some(c), None, None));
                }
                let mut tr_pct = ((1.0 - st.opacity) * 100.0).round() as f64;
                if dim_labelled(ui, "toolbar.node_transparency", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut tr_pct)
                            .speed(1.0)
                            .range(0.0..=100.0)
                            .suffix(" %"),
                    )
                })
                .changed()
                {
                    node_edit = Some((i, None, Some(1.0 - tr_pct as f32 / 100.0), None));
                }
                let mut pos = st.pos * 100.0;
                let r = dim_labelled(ui, "toolbar.node_position", |ui| {
                    ui.add_enabled(
                        i > 0 && i + 1 < n,
                        crate::ui::field::NumField::new(&mut pos)
                            .speed(1.0)
                            .range(0.0..=100.0)
                            .suffix(" %"),
                    )
                });
                if r.changed() {
                    node_edit = Some((i, None, None, Some(pos / 100.0)));
                }
            } else {
                if let Some(first) = f.stops.first_mut() {
                    if color_button(ui, &mut first.color, mix.has(FillField::StartColor)) {
                        set(FillField::StartColor, &mut changed);
                    }
                }
                if let Some(last) = f.stops.last_mut() {
                    if color_button(ui, &mut last.color, mix.has(FillField::EndColor)) {
                        set(FillField::EndColor, &mut changed);
                    }
                }
            }
            if f.kind != FountainKind::Points {
                // Reverse: the colours run the other way (#4274).
                if ui
                    .add_enabled(!shapes.is_empty(), crate::ui::btn_icons::Ib::new("edit_fill.reverse"))
                    .rich_tip(crate::ui::tips::pair(
                        "edit_fill.reverse",
                        "edit_fill.reverse_tip",
                    ))
                    .clicked()
                {
                    reverse_gradient = true;
                }
                if dim_labelled_as(ui, "toolbar.angle", "toolbar.fill_angle_desc", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut f.angle)
                            .speed(1.0)
                            .range(-360.0..=360.0)
                            .fixed_decimals(1)
                            .suffix("°")
                            .mixed(mix.has(FillField::Angle)),
                    )
                })
                .changed()
                {
                    set(FillField::Angle, &mut changed);
                }
                let mut pad = f.edge_pad * 100.0;
                if dim_labelled(ui, "docker.edge_pad", |ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut pad)
                            .speed(1.0)
                            .range(0.0..=49.0)
                            .suffix(" %")
                            .mixed(mix.has(FillField::EdgePad)),
                    )
                })
                .changed()
                {
                    f.edge_pad = pad / 100.0;
                    set(FillField::EdgePad, &mut changed);
                }
            }
        }
        _ => {}
    }
    if changed {
        // Dragging in the picker is one step, and the colour joins the
        // document palette when the button is let go, as in the
        // Properties docker; not one step and one palette colour for
        // every colour passed over (#442).
        let live = app.live_fill.is_some() || ui.input(|i| i.pointer.any_down());
        if shapes.is_empty() {
            app.apply_fill_or_default(fill);
        } else if live && !matches!(fill, Fill::Fountain(_)) {
            app.apply_fill_live(fill);
        } else {
            app.patch_selection_fill(&old, &fill, &touched);
        }
    } else if let Some((i, c, o, p)) = node_edit {
        app.set_fountain_node(i, c, o, p, false);
    }
    if let Some(v) = spread_edit {
        app.set_color_point_spread(v);
    }
    if delete_point {
        app.delete_color_point();
    }
    if reverse_gradient {
        app.reverse_selection_gradients();
    }
    vsep(ui);
    // Copy Fill: the next click picks the object whose fill the
    // selection takes (#2471).
    let copy = ui
        .add_enabled(
            !shapes.is_empty(),
            crate::ui::btn_icons::Ib::new("toolbar.copy_fill").selected(app.pending_copy_fill),
        )
        .rich_tip(crate::ui::tips::keyed("toolbar.copy_fill"));
    if copy.clicked() {
        app.start_copy_fill();
    }
    // The selection's fill, to drag onto another object (#2523).
    fill_drag_swatch(app, ui, base.as_ref().filter(|_| !shapes.is_empty()));
    vsep(ui);
    crate::ui::propbar::bar_hint(ui, tr("toolbar.fill_hint"));
}

/// The Interactive Fill bar's swatch of the selected object's fill:
/// dragged onto another object, that object takes the whole fill (a
/// colour, a gradient with its stops, angle and transparency, a pattern),
/// one undo step; the pointer says whether letting go changes anything
/// and the object that would take it is framed (#2523).
fn fill_drag_swatch(app: &mut App, ui: &mut Ui, src: Option<&tracedraw_core::document::Shape>) {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(28.0, 18.0), egui::Sense::click_and_drag());
    let color = src.and_then(|s| crate::app::fill_preview_color(&crate::copy_props::shown_fill(s)));
    crate::ui::status::draw_swatch(ui.painter(), rect, color);
    let resp = resp.rich_tip(crate::ui::tips::keyed("toolbar.drag_fill"));
    let Some(src) = src else {
        app.fill_swatch_drag = None;
        return;
    };
    if resp.drag_started_by(egui::PointerButton::Primary) {
        app.fill_swatch_drag = Some(src.clone());
    }
    if app.fill_swatch_drag.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.fill_swatch_drag = None;
    }
    let pos = ui.ctx().pointer_latest_pos();
    if resp.dragged() {
        if let (Some(from), Some(pos)) = (app.fill_swatch_drag.as_ref().map(|s| s.id), pos) {
            let ctx = ui.ctx();
            let target = app.fill_swatch_target(pos, from);
            ctx.set_cursor_icon(if target.is_some() {
                egui::CursorIcon::Copy
            } else {
                egui::CursorIcon::NoDrop
            });
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("fill_swatch_drag"),
            ));
            if let Some(b) = target
                .and_then(|id| app.doc().find_shape(id))
                .map(|s| s.bounds())
            {
                let a = app
                    .view
                    .to_screen(tracedraw_core::geometry::Point::new(b.x0, b.y0));
                let c = app
                    .view
                    .to_screen(tracedraw_core::geometry::Point::new(b.x1, b.y1));
                painter.rect_stroke(
                    egui::Rect::from_two_pos(a, c).expand(2.0),
                    0.0,
                    egui::Stroke::new(1.5, crate::ui::icons::accent()),
                    egui::StrokeKind::Outside,
                );
            }
            let r =
                egui::Rect::from_min_size(pos + egui::vec2(12.0, 12.0), egui::Vec2::splat(16.0));
            painter.rect_filled(r.expand(1.0), 0.0, egui::Color32::WHITE);
            crate::ui::status::draw_swatch(&painter, r, color);
            ctx.request_repaint();
        }
    }
    if resp.drag_stopped() {
        let dragged = app.fill_swatch_drag.take();
        if let (Some(s), Some(p)) = (dragged, pos) {
            if !rect.contains(p) {
                app.drop_swatch_fill(&s, p);
            }
        }
    }
}

/// The Common Shapes tool's bar: the shape picked from a grid of
/// thumbnails, set by set; the last set, My shapes, holds the user's own
/// shapes, added from the selection and removed there (`my_shapes.rs`).
fn common_shapes_bar(app: &mut App, ui: &mut Ui) {
    use crate::common_shapes::Category;
    app.my_shapes.ensure_loaded();
    let popup = egui::Id::new("common_shapes_popup");
    let resp = dim_labelled(ui, "toolbar.shape", |ui| {
        ui.horizontal(|ui| {
            let (thumb, name) = match app.picked_my_shape() {
                Some(mine) => (my_shape_thumbnail(ui, mine, false, true), mine.name.clone()),
                None => (
                    shape_thumbnail(ui, app.common_shape, false, true),
                    app.common_shape.name(),
                ),
            };
            let name = ui.add(egui::Button::new(format!("{name} \u{23F7}")).frame(false));
            thumb.union(name)
        })
        .inner
    });
    egui::Popup::menu(&resp)
        .id(popup)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            // The tab shown: every set at once (All, #1650), one set, or
            // My shapes.
            let shown: ShapeTab = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(popup, || match app.my_shape {
                    Some(_) => ShapeTab::Mine,
                    None => ShapeTab::Set(app.common_shape.category()),
                })
            });
            ui.horizontal(|ui| {
                if ui
                    .iselectable(shown == ShapeTab::All, "shapes.all")
                    .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(popup, ShapeTab::All));
                }
                for c in Category::ALL {
                    if ui
                        .selectable_label(shown == ShapeTab::Set(c), tr(c.key()))
                        .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(popup, ShapeTab::Set(c)));
                    }
                }
                if ui
                    .iselectable(shown == ShapeTab::Mine, "shapes.mine")
                    .rich_tip(crate::ui::tips::pair("shapes.mine", "shapes.mine_desc"))
                    .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(popup, ShapeTab::Mine));
                }
            });
            ui.separator();
            let shown = match shown {
                ShapeTab::Mine => {
                    my_shapes_grid(app, ui);
                    return;
                }
                ShapeTab::All => None,
                ShapeTab::Set(c) => Some(c),
            };
            let sections = common_shape_sections(shown);
            let all = sections.len() > 1;
            let max_height = (ui.ctx().content_rect().height() * 0.7).max(200.0);
            // The popup's area keeps last frame's size: a scroll area
            // asked to be as tall as its contents (up to the limit) lets
            // it grow when the tab changes to All.
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .min_scrolled_height(max_height)
                .show(ui, |ui| {
                    for (c, shapes) in sections {
                        if all {
                            ui.label(
                                egui::RichText::new(tr(c.key()))
                                    .color(Tokens::text_dim())
                                    .size(11.0),
                            );
                        }
                        egui::Grid::new(("common_shapes_grid", c.key()))
                            .spacing([2.0, 2.0])
                            .show(ui, |ui| {
                                for (i, s) in shapes.into_iter().enumerate() {
                                    let on = app.my_shape.is_none() && app.common_shape == s;
                                    let picked =
                                        shape_thumbnail(ui, s, on, false).rich_tip(s.name());
                                    // The picker stays open until a click
                                    // outside it or on its button (#2361).
                                    if picked.clicked() {
                                        app.common_shape = s;
                                        app.my_shape = None;
                                    }
                                    if i % 9 == 8 {
                                        ui.end_row();
                                    }
                                }
                            });
                    }
                });
        });
    ui.label(
        egui::RichText::new(tr("toolbar.drag_to_draw"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
}

/// The Common Shapes picker's sections for the tab shown: the shapes of
/// one set, or with `None` (the All tab) every set in its order, each
/// under its name.
fn common_shape_sections(
    shown: Option<crate::common_shapes::Category>,
) -> Vec<(
    crate::common_shapes::Category,
    Vec<crate::common_shapes::CommonShape>,
)> {
    use crate::common_shapes::{Category, CommonShape};
    Category::ALL
        .into_iter()
        .filter(|c| shown.is_none_or(|s| s == *c))
        .map(|c| (c, CommonShape::of(c).collect()))
        .collect()
}

/// The tab of the Common Shapes picker: every set at once (All, #1650),
/// one set, or the user's own shapes (My shapes).
#[derive(Clone, Copy, Debug, PartialEq)]
enum ShapeTab {
    All,
    Set(crate::common_shapes::Category),
    Mine,
}

/// The My shapes set of the Common Shapes picker: Add Selection as Common
/// Shape, the shapes (a click picks one) and Remove for the one picked.
fn my_shapes_grid(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let has = !app.selection.is_empty();
        if ui
            .add_enabled(has, crate::ui::btn_icons::Ib::new("menu.object.add_common_shape"))
            .rich_tip(crate::ui::tips::pair(
                "menu.object.add_common_shape",
                "shapes.mine_add_desc",
            ))
            .rich_disabled_tip(crate::ui::tips::pair(
                "menu.object.add_common_shape",
                "shapes.mine_add_desc",
            ))
            .clicked()
        {
            app.add_selection_as_common_shape();
        }
        if ui
            .add_enabled(
                app.picked_my_shape().is_some(),
                crate::ui::btn_icons::Ib::new("shapes.mine_remove"),
            )
            .rich_tip(crate::ui::tips::pair(
                "shapes.mine_remove",
                "shapes.mine_remove_desc",
            ))
            .rich_disabled_tip(crate::ui::tips::pair(
                "shapes.mine_remove",
                "shapes.mine_remove_desc",
            ))
            .clicked()
        {
            if let Some(uid) = app.my_shape {
                app.remove_common_shape(uid);
            }
        }
    });
    if app.my_shapes.shapes.is_empty() {
        ui.label(
            egui::RichText::new(tr("shapes.mine_empty"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        return;
    }
    let mut picked = None;
    let mut remove = None;
    let mut rename = None;
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            egui::Grid::new("my_shapes_grid")
                .spacing([2.0, 2.0])
                .show(ui, |ui| {
                    for (i, s) in app.my_shapes.shapes.iter().enumerate() {
                        let on = app.my_shape == Some(s.uid);
                        let r = my_shape_thumbnail(ui, s, on, false).rich_tip(s.name.clone());
                        if r.clicked() {
                            picked = Some(s.uid);
                        }
                        crate::ui::context_menus::filter_popup(
                            egui::Popup::context_menu(&r),
                            &app.settings.context_menus,
                            "my_shapes",
                        )
                        .show(|ui| {
                            let _scope = crate::ui::context_menus::Scope::new(
                                &app.settings.context_menus,
                                "my_shapes",
                            );
                            for menu_key in crate::ui::context_menu_filter::ordered_keys(&[
                                "shapes.mine_rename",
                                "shapes.mine_remove",
                            ])
                            .iter()
                            .copied()
                            {
                                match menu_key {
                                    "shapes.mine_rename" => {
                                        if crate::ui::context_menus::show_item(
                                            ui,
                                            "shapes.mine_rename",
                                        ) && ui.ibutton("shapes.mine_rename").clicked()
                                        {
                                            rename = Some(s.uid);
                                            ui.close();
                                        }
                                    }
                                    "shapes.mine_remove"
                                        if crate::ui::context_menus::show_item(
                                            ui,
                                            "shapes.mine_remove",
                                        ) && ui.ibutton("shapes.mine_remove").clicked() =>
                                    {
                                        remove = Some(s.uid);
                                        ui.close();
                                    }
                                    _ => {}
                                }
                            }
                        });
                        if i % 9 == 8 {
                            ui.end_row();
                        }
                    }
                });
        });
    if let Some(uid) = remove {
        app.remove_common_shape(uid);
    } else if let Some(uid) = picked {
        app.my_shape = Some(uid);
    }
    if let Some(uid) = rename {
        if let Some(s) = app.my_shapes.get(uid) {
            app.my_shape_naming = Some((uid, s.name.clone()));
        }
    }
}

/// The name of a shape of My shapes asked in a small dialog: right after
/// Add Selection as Common Shape (the name made up for it shown, kept on
/// Skip or Escape) and by Rename on a shape's menu (#2360).
pub fn my_shape_name_dialog(app: &mut App, ctx: &egui::Context) {
    let Some((uid, _)) = app.my_shape_naming else {
        return;
    };
    if app.my_shapes.get(uid).is_none() {
        app.my_shape_naming = None;
        return;
    }
    let mut done: Option<bool> = None;
    let modal = egui::Modal::new(egui::Id::new("my_shape_name")).show(ctx, |ui| {
        ui.set_width(320.0);
        ui.label(egui::RichText::new(tr("shapes.mine_name_title")).strong());
        ui.label(
            egui::RichText::new(tr("shapes.mine_name_desc"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        ui.add_space(6.0);
        let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if let Some((_, name)) = app.my_shape_naming.as_mut() {
            let edit = ui.add(
                egui::TextEdit::singleline(name)
                    .char_limit(crate::my_shapes::MAX_NAME)
                    .desired_width(f32::INFINITY),
            );
            // Focused and all selected at first: typing replaces it.
            let first = ui.data_mut(|d| {
                let seen = d.get_temp::<u64>(egui::Id::new("my_shape_name_for"));
                d.insert_temp(egui::Id::new("my_shape_name_for"), uid);
                seen != Some(uid)
            });
            if first {
                edit.request_focus();
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                    let all = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(name.chars().count()),
                    );
                    st.cursor.set_char_range(Some(all));
                    st.store(ui.ctx(), edit.id);
                }
            }
        }
        if enter {
            done = Some(true);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui
                .add_sized([100.0, 26.0], crate::ui::btn_icons::Ib::new("dialog.ok"))
                .clicked()
            {
                done = Some(true);
            }
            if ui
                .add_sized([100.0, 26.0], crate::ui::btn_icons::Ib::new("dialog.skip"))
                .clicked()
            {
                done = Some(false);
            }
        });
    });
    if modal.should_close() && done.is_none() {
        done = Some(false);
    }
    if let Some(keep) = done {
        if let Some((uid, name)) = app.my_shape_naming.take() {
            if keep {
                app.rename_common_shape(uid, &name);
            }
        }
        ctx.data_mut(|d| d.remove::<u64>(egui::Id::new("my_shape_name_for")));
    }
}

/// A shape of My shapes drawn small, in its own proportions.
fn my_shape_thumbnail(
    ui: &mut Ui,
    shape: &crate::my_shapes::MyShape,
    on: bool,
    small: bool,
) -> egui::Response {
    let a = shape.aspect.clamp(0.05, 20.0);
    let (w, h) = if a >= 1.0 { (1.0, 1.0 / a) } else { (a, 1.0) };
    let r = Rect::new(
        (1.0 - w) / 2.0,
        (1.0 - h) / 2.0,
        (1.0 + w) / 2.0,
        (1.0 + h) / 2.0,
    );
    path_thumbnail(ui, &shape.path(r), on, small)
}

/// A shape's outline drawn small, as a button (`on`: the one picked).
fn shape_thumbnail(
    ui: &mut Ui,
    shape: crate::common_shapes::CommonShape,
    on: bool,
    small: bool,
) -> egui::Response {
    path_thumbnail(ui, &shape.path(Rect::new(0.0, 0.0, 1.0, 1.0)), on, small)
}

/// An outline in the unit square drawn small, as a button.
fn path_thumbnail(
    ui: &mut Ui,
    path: &tracedraw_core::geometry::BezPath,
    on: bool,
    small: bool,
) -> egui::Response {
    use tracedraw_core::geometry::PathEl;
    let side = if small { 22.0 } else { 34.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
    let painter = ui.painter();
    if on || resp.hovered() {
        let fill = if on {
            Tokens::tool_active()
        } else {
            Tokens::tool_hover()
        };
        painter.rect_filled(rect, 2.0, fill);
    }
    let inner = rect.shrink(if small { 3.0 } else { 6.0 });
    // Page y runs up: the box's bottom is the thumbnail's bottom.
    let to_screen = |x: f64, y: f64| {
        egui::pos2(
            inner.left() + x as f32 * inner.width(),
            inner.bottom() - y as f32 * inner.height(),
        )
    };
    let stroke = egui::Stroke::new(1.0, Tokens::icon());
    let mut run: Vec<egui::Pos2> = Vec::new();
    let flush = |run: &mut Vec<egui::Pos2>, closed: bool| {
        if run.len() > 1 {
            let mut pts = std::mem::take(run);
            if closed {
                if let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
        run.clear();
    };
    tracedraw_core::geometry::flatten(path, 0.005, &mut |el| match el {
        PathEl::MoveTo(p) => {
            flush(&mut run, false);
            run.push(to_screen(p.x, p.y));
        }
        PathEl::LineTo(p) => run.push(to_screen(p.x, p.y)),
        PathEl::ClosePath => flush(&mut run, true),
        _ => {}
    });
    flush(&mut run, false);
    resp
}

/// The Drop Shadow and Inner Shadow tools' buttons at the start of both
/// shadow bars, the one in use pushed in: a click changes tool, as in
/// CorelDRAW. Users looked for an inner shadow on the Drop Shadow bar and
/// took its feather direction Inside for it (discussion #2462).
fn shadow_tool_buttons(app: &mut App, ui: &mut Ui) {
    for (tool, name, desc) in [
        (Tool::DropShadow, "tool.drop_shadow", "tooldesc.drop_shadow"),
        (
            Tool::InnerShadow,
            "tool.inner_shadow",
            "tooldesc.inner_shadow",
        ),
    ] {
        let on = app.tool == tool;
        if crate::ui::propbar::tool_button(ui, tool, &crate::ui::tips::pair(name, desc), true, on)
            .clicked()
            && !on
        {
            app.set_tool(tool);
        }
    }
    vsep(ui);
}

/// The Inner Shadow tool's property bar (#2473): offset, colour, opacity,
/// feathering and merge mode of the selected object's inner shadow, else
/// of the next one dragged, and a button that removes it.
fn inner_shadow_bar(app: &mut App, ui: &mut Ui) {
    use tracedraw_core::{geometry::Vec2 as CVec2, live::Effect};
    shadow_tool_buttons(app, ui);
    let current = app.selected_inner_shadow_at();
    let has_selection = !app.selection.is_empty();
    let (mut offset, mut st) = current.unwrap_or((CVec2::new(2.0, -2.0), app.inner_shadow));
    let mut changed = false;
    // Apply where the Drop Shadow bar has it, after the tool buttons, and
    // always there (greyed while the object has one), so it is not lost
    // past the end of a narrow bar (#3353).
    ui.label(
        egui::RichText::new(tr("effect.inner_shadow"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let apply = ui
        .add_enabled(
            has_selection && current.is_none(),
            crate::ui::btn_icons::Ib::new("docker.apply"),
        )
        .rich_tip(crate::ui::tips::pair(
            "docker.apply",
            "toolbar.apply_inner_shadow_desc",
        ))
        .clicked();
    let mut dx = offset.x;
    let mut dy = offset.y;
    changed |= dim_labelled_as(
        ui,
        "docker.offset",
        "toolbar.inner_shadow_offset_desc",
        |ui| {
            ui.add(
                crate::ui::field::NumField::new(&mut dx)
                    .speed(0.1)
                    .range(-500.0..=500.0)
                    .fixed_decimals(2)
                    .suffix(" mm"),
            )
        },
    )
    .changed();
    changed |= ui
        .add(
            crate::ui::field::NumField::new(&mut dy)
                .speed(0.1)
                .range(-500.0..=500.0)
                .fixed_decimals(2)
                .suffix(" mm"),
        )
        .rich_tip(crate::ui::tips::pair(
            "docker.offset",
            "toolbar.inner_shadow_offset_desc",
        ))
        .changed();
    offset = CVec2::new(dx, dy);
    if crate::ui::color_picker::color_button(ui, &mut st.color) {
        changed = true;
    }
    let mut opacity = (st.opacity * 100.0).round();
    if dim_labelled_as(ui, "toolbar.opacity", "toolbar.shadow_opacity_desc", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut opacity)
                .range(0.0..=100.0)
                .suffix(" %"),
        )
    })
    .changed()
    {
        st.opacity = opacity / 100.0;
        changed = true;
    }
    if dim_labelled(ui, "toolbar.feathering", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut st.blur)
                .speed(0.1)
                .range(0.0..=50.0)
                .suffix(" mm"),
        )
    })
    .changed()
    {
        changed = true;
    }
    dim_labelled(ui, "transparency.merge_mode", |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("inner_shadow_merge")
            .selected_text(st.merge.name())
            .width(90.0)
            .show_ui(ui, |ui| {
                for m in tracedraw_core::live::MergeMode::ALL {
                    if ui.selectable_label(st.merge == m, m.name()).clicked() {
                        st.merge = m;
                        changed = true;
                    }
                }
            })
    });
    let effect = Effect::InnerShadow {
        offset,
        color: st.color,
        opacity: st.opacity,
        blur: st.blur,
        merge: st.merge,
        spread: st.spread,
    };
    if changed {
        app.inner_shadow = st;
        if current.is_some() {
            app.push_effect(effect.clone(), true);
        }
    }
    if apply {
        app.push_effect(effect.clone(), true);
    }
    vsep(ui);
    if ui
        .add_enabled(
            current.is_some(),
            crate::ui::btn_icons::Ib::new("toolbar.clear_inner_shadow"),
        )
        .rich_tip(crate::ui::tips::keyed("toolbar.clear_inner_shadow"))
        .clicked()
    {
        app.remove_effects_of_kind(&effect);
    }
    if current.is_none() {
        crate::ui::propbar::bar_hint(ui, tr("hint.bar_inner_shadow"));
    }
}

/// The Drop Shadow tool's property bar: presets, opacity, feathering and
/// its direction and edges, merge mode, the flat offset or the
/// perspective angle, stretch and fade, colour, Break Apart and Clear.
/// The Drop Shadow bar's less used fields: the feather direction and
/// edges and the merge mode. True when one changed.
fn shadow_feather_part(ui: &mut Ui, sh: &mut tracedraw_core::Shadow) -> bool {
    use tracedraw_core::shadow::{FeatherDirection, FeatherEdges};
    let mut changed = false;
    let dir_key = |d: FeatherDirection| match d {
        FeatherDirection::Inside => "shadow.feather_inside",
        FeatherDirection::Middle => "shadow.feather_middle",
        FeatherDirection::Outside => "shadow.feather_outside",
        FeatherDirection::Average => "shadow.feather_average",
    };
    crate::ui::keynav::ComboBox::from_id_salt("shadow_feather_dir")
        .selected_text(tr(dir_key(sh.feather_direction)))
        .width(80.0)
        .show_ui(ui, |ui| {
            for d in FeatherDirection::ALL {
                if ui
                    .selectable_label(sh.feather_direction == d, tr(dir_key(d)))
                    .clicked()
                {
                    sh.feather_direction = d;
                    changed = true;
                }
            }
        })
        .response
        .rich_tip(tr("shadow.feather_direction"));
    let edge_key = |e: FeatherEdges| match e {
        FeatherEdges::Linear => "shadow.edges_linear",
        FeatherEdges::Squared => "shadow.edges_squared",
        FeatherEdges::InvertedSquared => "shadow.edges_inverted_squared",
        FeatherEdges::Flat => "shadow.edges_flat",
    };
    crate::ui::keynav::ComboBox::from_id_salt("shadow_feather_edges")
        .selected_text(tr(edge_key(sh.feather_edges)))
        .width(96.0)
        .show_ui(ui, |ui| {
            for e in FeatherEdges::ALL {
                if ui
                    .selectable_label(sh.feather_edges == e, tr(edge_key(e)))
                    .clicked()
                {
                    sh.feather_edges = e;
                    changed = true;
                }
            }
        })
        .response
        .rich_tip(tr("shadow.feather_edges"));
    dim_labelled(ui, "transparency.merge_mode", |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("shadow_merge")
            .selected_text(sh.merge.name())
            .width(90.0)
            .show_ui(ui, |ui| {
                for m in tracedraw_core::live::MergeMode::ALL {
                    if ui.selectable_label(sh.merge == m, m.name()).clicked() {
                        sh.merge = m;
                        changed = true;
                    }
                }
            })
    });
    changed
}

fn shadow_bar(app: &mut App, ui: &mut Ui, shapes: &[tracedraw_core::Shape]) {
    use tracedraw_core::shadow::{Perspective, ShadowEdge};
    let dim = |ui: &mut Ui, key: &str| {
        ui.label(
            egui::RichText::new(tr(key))
                .color(Tokens::text_dim())
                .size(11.0),
        );
    };
    // The shadow the handles are on: the first selected object with one.
    let first = app.selected_shadow().map(|(_, sh, _)| sh);
    let mut sh = app.shadow_bar_shadow();
    let mut changed = false;
    shadow_tool_buttons(app, ui);
    dim(ui, "toolbar.drop_shadow");
    if ui
        .add_enabled(
            !shapes.is_empty() && first.is_none(),
            crate::ui::btn_icons::Ib::new("docker.apply"),
        )
        .rich_tip(crate::ui::tips::pair(
            "docker.apply",
            "toolbar.apply_shadow_desc",
        ))
        .clicked()
    {
        app.set_shadow(Some(sh), false);
    }
    let mut preset = None;
    crate::ui::keynav::ComboBox::from_id_salt("shadow_presets")
        .selected_text(tr("shadow.presets"))
        .width(110.0)
        .show_ui(ui, |ui| {
            for (key, _) in tracedraw_core::Shadow::presets() {
                if ui
                    .selectable_label(false, tr(&format!("shadow.preset.{key}")))
                    .clicked()
                {
                    preset = Some(key);
                }
            }
        })
        .response
        .rich_tip(crate::ui::tips::keyed("shadow.presets"));
    if let Some(key) = preset {
        app.apply_shadow_preset(key);
        return;
    }
    vsep(ui);
    // Flat or standing on an edge.
    let kind_key = |p: Option<ShadowEdge>| match p {
        None => "shadow.flat",
        Some(ShadowEdge::Bottom) => "shadow.edge_bottom",
        Some(ShadowEdge::Top) => "shadow.edge_top",
        Some(ShadowEdge::Left) => "shadow.edge_left",
        Some(ShadowEdge::Right) => "shadow.edge_right",
    };
    let current = sh.perspective.map(|p| p.edge);
    crate::ui::keynav::ComboBox::from_id_salt("shadow_kind")
        .selected_text(tr(kind_key(current)))
        .width(110.0)
        .show_ui(ui, |ui| {
            let mut options = vec![None];
            options.extend(ShadowEdge::ALL.iter().map(|e| Some(*e)));
            for o in options {
                if ui.selectable_label(current == o, tr(kind_key(o))).clicked() {
                    sh.perspective = o.map(|e| {
                        let mut per = Perspective::new(e);
                        if let Some(old) = sh.perspective {
                            per.fade = old.fade;
                            per.stretch = old.stretch;
                        }
                        per
                    });
                    changed = true;
                }
            }
        })
        .response
        .rich_tip(crate::ui::tips::pair(
            "toolbar.shadow_kind",
            "toolbar.shadow_kind_desc",
        ));
    let mut opacity = (sh.opacity * 100.0).round();
    if dim_labelled_as(ui, "toolbar.opacity", "toolbar.shadow_opacity_desc", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut opacity)
                .range(0.0..=100.0)
                .suffix(" %"),
        )
    })
    .changed()
    {
        sh.opacity = opacity / 100.0;
        changed = true;
    }
    let mut blur = sh.blur;
    if dim_labelled(ui, "toolbar.feathering", |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut blur)
                .speed(0.1)
                .range(0.0..=50.0)
                .suffix(" mm"),
        )
    })
    .changed()
    {
        sh.blur = blur;
        changed = true;
    }
    // Feather direction, edges and merge mode: under "···" unless put
    // on the bar (#4568).
    use crate::ui::propbar::{on_bar, MORE_SHADOW_FEATHER};
    if on_bar(app, MORE_SHADOW_FEATHER) {
        changed |= shadow_feather_part(ui, &mut sh);
    }
    vsep(ui);
    match sh.perspective.as_mut() {
        None => {
            let mut dx = sh.offset.x;
            let mut dy = sh.offset.y;
            changed |= dim_labelled_as(ui, "docker.offset", "toolbar.shadow_offset_desc", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut dx)
                        .speed(0.1)
                        .suffix(" mm"),
                )
            })
            .changed();
            changed |= ui
                .add(
                    crate::ui::field::NumField::new(&mut dy)
                        .speed(0.1)
                        .suffix(" mm"),
                )
                .rich_tip(crate::ui::tips::pair(
                    "docker.offset",
                    "toolbar.shadow_offset_desc",
                ))
                .changed();
            sh.offset = tracedraw_core::geometry::Vec2::new(dx, dy);
        }
        Some(per) => {
            changed |= dim_labelled_as(ui, "shadow.angle", "toolbar.shadow_angle_desc", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut per.angle)
                        .range(-360.0..=360.0)
                        .suffix("°"),
                )
            })
            .changed();
            let mut stretch = (per.stretch * 100.0).round();
            if dim_labelled(ui, "shadow.stretch", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut stretch)
                        .range(0.0..=1000.0)
                        .suffix(" %"),
                )
            })
            .changed()
            {
                per.stretch = stretch / 100.0;
                changed = true;
            }
            let mut fade = (per.fade * 100.0).round();
            if dim_labelled(ui, "shadow.fade", |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut fade)
                        .range(0.0..=100.0)
                        .suffix(" %"),
                )
            })
            .changed()
            {
                per.fade = fade / 100.0;
                changed = true;
            }
        }
    }
    if crate::ui::color_picker::color_button(ui, &mut sh.color) {
        changed = true;
    }
    vsep(ui);
    if ui
        .add_enabled(
            app.can_break_shadow_apart(),
            crate::ui::btn_icons::Ib::new("shadow.break_apart"),
        )
        .rich_tip(tr("shadow.break_apart_tip"))
        .clicked()
    {
        app.break_shadow_apart();
    }
    if ui
        .add_enabled(
            first.is_some(),
            crate::ui::btn_icons::Ib::new("toolbar.clear_shadow"),
        )
        .rich_tip(crate::ui::tips::keyed("toolbar.clear_shadow"))
        .clicked()
    {
        app.set_shadow(None, false);
    }
    crate::ui::propbar::more_menu(
        app,
        ui,
        "shadow",
        &[(MORE_SHADOW_FEATHER, "shadow.feather_group", true)],
        |_, ui, _| {
            ui.horizontal(|ui| changed |= shadow_feather_part(ui, &mut sh));
        },
    );
    if changed {
        app.shadow_bar_changed(sh, first.is_some());
    }
    if shapes.is_empty() {
        dim(ui, "toolbar.shadow_hint");
    }
}

/// The Selection mode list: nodes are chosen by a rectangle or by a
/// freehand loop drawn around them. The Shape tool's bar and the Mesh
/// Fill tool's share it (discussion #2730).
pub fn node_selection_mode(app: &mut App, ui: &mut Ui) {
    ui.label(tr("toolbar.selection_mode"));
    let mode_text = |lasso: bool| {
        if lasso {
            tr("toolbar.freehand")
        } else {
            tr("toolbar.rectangular")
        }
    };
    crate::ui::keynav::ComboBox::from_id_salt("node_selection_mode")
        .selected_text(mode_text(app.node_lasso))
        .width(96.0)
        .show_ui(ui, |ui| {
            for lasso in [false, true] {
                ui.selectable_value(&mut app.node_lasso, lasso, mode_text(lasso));
            }
        })
        .response
        .rich_tip(crate::ui::tips::pair(
            "toolbar.selection_mode_tip",
            "toolbar.selection_mode_desc",
        ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::dialogs::Dialog;

    /// #6583: the five text alignments are commands of their own on the
    /// Commands page, also before the text bar was shown, and a shortcut
    /// of the user's for one picks it on the bar's alignment list.
    #[test]
    fn text_alignments_take_shortcuts_of_their_own() {
        let ids: Vec<String> = text_align_commands().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), 5);
        assert!(ids.iter().all(|id| id.starts_with(crate::ui::propbar::BAR_COMMAND)));
        assert_eq!(
            text_align_command_name(&text_align_command(tracedraw_core::TextAlign::Right)),
            Some(tr("toolbar.align_right"))
        );
        let mut app = App::headless();
        let ctx = egui::Context::default();
        let id = text_align_command(tracedraw_core::TextAlign::ForceJustify);
        crate::ui::propbar::fire_bar_command(&id);
        crate::ui::propbar::arm_bar_command();
        let mut picked = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            picked = text_align_list(&mut app, ui);
        });
        out.textures_delta.clear();
        assert!(picked);
        assert_eq!(app.text_align, tracedraw_core::TextAlign::ForceJustify);
        assert_eq!(crate::ui::propbar::disarm_bar_command(), None);
    }

    /// #3352: with the Speech Balloon tool and a balloon selected, a
    /// click on another style in the property bar turns that balloon to
    /// the style, keeping its box and the tip of its tail.
    #[test]
    fn a_style_clicked_on_the_bar_changes_the_selected_balloon() {
        use crate::balloons::{Balloon, BalloonStyle};
        let mut app = App::headless();
        app.set_tool(Tool::Balloon);
        app.create_box_shape(
            tracedraw_core::geometry::Point::new(10.0, 50.0),
            tracedraw_core::geometry::Point::new(50.0, 70.0),
        );
        let (id, before, _) = app.selected_balloons()[0];
        let ctx = crate::theme::ui_context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(6000.0, 60.0));
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| property_bar(app, ui),
            );
            out.textures_delta.clear();
            out.shapes.iter().find_map(|c| match &c.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == tr("balloon.thought") => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        run(&mut app, Vec::new());
        let at = run(&mut app, Vec::new()).expect("the Thought style on the bar");
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![egui::Event::PointerMoved(at)]);
        run(&mut app, vec![press(true)]);
        run(&mut app, vec![press(false)]);
        run(&mut app, Vec::new());
        let s = app.doc().find_shape(id).expect("balloon");
        let after = Balloon::of(s).expect("still a balloon");
        assert_eq!(after.style, BalloonStyle::Thought, "the selected balloon");
        assert_eq!(after.body, before.body, "same box");
        assert_eq!(after.tip, before.tip, "same tail tip");
    }

    /// #5536: with Options > Edit "Text fields first", the font, size and
    /// style controls sit at the same place on the bar with text selected
    /// by the Pick tool and with the same text in the Text tool (what a
    /// double click switches to), and the object fields come after them.
    /// Off (the default) the object fields still come first.
    #[test]
    fn the_text_controls_keep_their_place_when_text_goes_into_editing() {
        tracedraw_text::install();
        let mut app = App::headless();
        app.show_welcome = false;
        app.settings.text_fields_first = true;
        app.start_text(tracedraw_core::geometry::Point::new(10.0, 20.0), None);
        app.text_insert("Hello");
        app.finish_text();
        let id = app.selection[0];
        let ctx = crate::theme::ui_context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(6000.0, 60.0));
        // The left edge of the first text on the bar that is `label`.
        let left_of = |app: &mut App, label: &str| -> Option<f32> {
            let mut found = None;
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| property_bar(app, ui),
                );
                out.textures_delta.clear();
                found = out
                    .shapes
                    .iter()
                    .filter_map(|c| match &c.shape {
                        egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect().min.x)
                        }
                        _ => None,
                    })
                    .reduce(f32::min);
            }
            found
        };
        // The bold, italic, underline and strikethrough buttons.
        app.select(vec![id]);
        app.set_tool(Tool::Pick);
        let picked = left_of(&mut app, "B").expect("Bold on the Pick bar");
        let size_picked = left_of(&mut app, "U").expect("Underline on the Pick bar");
        app.set_tool(Tool::Text);
        let editing = left_of(&mut app, "B").expect("Bold on the Text bar");
        let size_editing = left_of(&mut app, "U").expect("Underline on the Text bar");
        assert!((picked - editing).abs() < 1.0, "{picked} against {editing}");
        assert!(
            (size_picked - size_editing).abs() < 1.0,
            "{size_picked} against {size_editing}"
        );
        // The object fields (the X of the position) come after them.
        app.set_tool(Tool::Pick);
        let x_label = left_of(&mut app, "X:").expect("the X field on the Pick bar");
        assert!(x_label > picked, "{x_label} after {picked}");
        // Off, the bar is as before: the object fields first.
        app.settings.text_fields_first = false;
        let bold = left_of(&mut app, "B").expect("Bold on the Pick bar");
        let x_label = left_of(&mut app, "X:").expect("the X field on the Pick bar");
        assert!(x_label < bold, "{x_label} before {bold}");
    }

    /// #1892: with a drawing tool and nothing selected, the property bar
    /// shows the outline of the next object (width, line style,
    /// arrowheads) and follows the defaults when they change.
    #[test]
    fn drawing_tools_show_the_outline_of_the_next_object() {
        fn bar_texts(app: &mut App) -> Vec<String> {
            let ctx = crate::theme::ui_context();
            let mut texts = Vec::new();
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(6000.0, 60.0),
                        )),
                        ..Default::default()
                    },
                    |ui| property_bar(app, ui),
                );
                out.textures_delta.clear();
                texts = out
                    .shapes
                    .iter()
                    .filter_map(|c| match &c.shape {
                        egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                        _ => None,
                    })
                    .collect();
            }
            texts
        }
        let dashed: &[f64] = crate::ui::propbar::DASHES[1];
        for tool in [
            Tool::Freehand,
            Tool::TwoPointLine,
            Tool::Rectangle,
            Tool::Ellipse,
        ] {
            let mut app = App::headless();
            app.set_tool(tool);
            assert!(app.selection.is_empty());
            let texts = bar_texts(&mut app);
            assert!(
                texts.contains(&crate::ui::propbar::dash_label(&[])),
                "{tool:?}: {texts:?}"
            );
            let mut st = app.default_stroke().unwrap_or_default();
            st.dash = dashed.to_vec();
            app.change_defaults(
                &crate::defaults::DefaultChange::Outline(Some(st)),
                [true, false, false],
            );
            let texts = bar_texts(&mut app);
            assert!(
                texts.contains(&crate::ui::propbar::dash_label(dashed)),
                "{tool:?}: {texts:?}"
            );
        }
    }

    /// One frame of the whole window; the texts it drew and where.
    fn frame(
        ctx: &egui::Context,
        app: &mut App,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_string(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect()
    }

    /// The Save button: lit for a drawing never saved and for one with
    /// changes, pale once it is saved (#2640).
    #[test]
    fn the_save_button_is_pale_once_the_drawing_is_saved() {
        let mut app = App::headless();
        assert!(save_button_lit(&app), "never saved");
        let dir = std::env::temp_dir().join(format!("tracedraw-2640-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("saved.tdraw");
        app.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
            radius: 0.0,
            corners: None,
        });
        app.save_to(path.clone());
        assert!(!save_button_lit(&app), "saved: pale");
        app.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(20.0, 0.0, 30.0, 10.0),
            radius: 0.0,
            corners: None,
        });
        assert!(save_button_lit(&app), "changed again: lit");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Customization > Appearance > Leaner drawing tools' bar (#5358):
    /// the Freehand bar with nothing selected leaves out the page's
    /// controls and nudge distances; off, they are there as before.
    #[test]
    fn the_leaner_drawing_bar_leaves_out_the_page_and_nudge_controls() {
        let ctx = crate::theme::ui_context();
        let nudge = crate::ui::tips::keyed("toolbar.nudge_tip");
        for lean in [false, true] {
            let mut app = App::headless();
            app.show_welcome = false;
            app.settings.drawing_bar_compact = lean;
            app.choose_tool(Tool::Freehand);
            frame(&ctx, &mut app, Vec::new());
            crate::ui::tips::start_recording();
            frame(&ctx, &mut app, Vec::new());
            let seen = crate::ui::tips::recorded();
            assert_eq!(seen.contains(&nudge), !lean, "lean: {lean}");
            // The Freehand's own controls stay.
            let own = crate::ui::tips::pair(
                "toolbar.freehand_edit_selected",
                "toolbar.freehand_edit_selected_desc",
            );
            assert!(seen.contains(&own), "lean: {lean}");
        }
    }

    /// The Pick tool's bar shows the Nudge, Super nudge and Micro nudge
    /// distances with nothing selected and with an object selected; a
    /// value typed there is the one the arrow keys use (#2608).
    #[test]
    fn the_pick_bar_shows_and_sets_the_nudge_distances() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.units = crate::app::Units::Millimeters;
        app.nudge_mm = 1.5;
        app.settings.super_nudge_mm = 7.25;
        app.settings.micro_nudge_mm = 0.125;
        // On the object bar they wait under "···" until put on it (#4568).
        crate::ui::propbar::set_on_bar(&mut app, crate::ui::propbar::MORE_NUDGE, true);
        let tips = [
            crate::ui::tips::keyed("toolbar.nudge_tip"),
            crate::ui::tips::keyed("toolbar.super_nudge_tip"),
            crate::ui::tips::keyed("toolbar.micro_nudge_tip"),
        ];
        let shows = |texts: &[(String, egui::Rect)], v: &str| {
            texts
                .iter()
                .find(|(t, _)| t.starts_with(v))
                .map(|(_, r)| *r)
        };
        // Nothing selected.
        crate::ui::tips::start_recording();
        let texts = frame(&ctx, &mut app, Vec::new());
        let seen = crate::ui::tips::recorded();
        for t in &tips {
            assert!(seen.contains(t), "nothing selected: {t}");
        }
        for v in ["1.5", "7.25", "0.125"] {
            assert!(shows(&texts, v).is_some(), "nothing selected: {v}");
        }
        // An object selected.
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        frame(&ctx, &mut app, Vec::new());
        crate::ui::tips::start_recording();
        let texts = frame(&ctx, &mut app, Vec::new());
        let seen = crate::ui::tips::recorded();
        for t in &tips {
            assert!(seen.contains(t), "object selected: {t}");
        }
        // The Super nudge typed over: 3 mm.
        let at = shows(&texts, "7.25").expect("super nudge shown").center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |k: egui::Key| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
        frame(&ctx, &mut app, vec![button(true)]);
        frame(&ctx, &mut app, vec![button(false)]);
        let mut clear = vec![key(egui::Key::End)];
        clear.extend((0..12).map(|_| key(egui::Key::Backspace)));
        frame(&ctx, &mut app, clear);
        frame(&ctx, &mut app, vec![egui::Event::Text("3".into())]);
        frame(&ctx, &mut app, vec![key(egui::Key::Enter)]);
        frame(&ctx, &mut app, Vec::new());
        assert!(
            (app.settings.super_nudge_mm - 3.0).abs() < 1e-9,
            "{}",
            app.settings.super_nudge_mm
        );
        assert_eq!(app.nudge_mm, 1.5);
        assert_eq!(app.settings.micro_nudge_mm, 0.125);
    }

    /// The Inner Shadow bar has Apply where the Drop Shadow bar has it,
    /// right after the tool buttons; it gives the selected object an
    /// inner shadow and stays on the bar, greyed, once it has one (#3353).
    #[test]
    fn the_inner_shadow_bar_applies_like_the_drop_shadow_bar() {
        use crate::tools::Tool;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.set_tool(Tool::InnerShadow);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        frame(&ctx, &mut app, Vec::new());
        let texts = frame(&ctx, &mut app, Vec::new());
        let find = |texts: &[(String, egui::Rect)], v: &str| {
            texts.iter().find(|(t, _)| t == v).map(|(_, r)| *r)
        };
        let apply = find(&texts, &tr("docker.apply")).expect("Apply on the bar");
        let offset = find(&texts, &tr("docker.offset")).expect("the offset");
        assert!(apply.max.x < offset.min.x, "Apply before the settings");
        assert!(app.selected_inner_shadow_at().is_none());
        let at = apply.center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
        frame(&ctx, &mut app, vec![button(true)]);
        frame(&ctx, &mut app, vec![button(false)]);
        assert!(app.selected_inner_shadow_at().is_some(), "applied");
        let texts = frame(&ctx, &mut app, Vec::new());
        assert!(find(&texts, &tr("docker.apply")).is_some(), "still there");
    }

    /// Both shadow bars start with the Drop Shadow and Inner Shadow tools'
    /// buttons, the one in use pushed in; a click on the other changes
    /// tool (discussion #2462).
    #[test]
    fn the_shadow_bars_switch_between_drop_and_inner_shadow() {
        use crate::tools::Tool;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let tips = [
            crate::ui::tips::pair("tool.drop_shadow", "tooldesc.drop_shadow"),
            crate::ui::tips::pair("tool.inner_shadow", "tooldesc.inner_shadow"),
        ];
        for tool in [Tool::DropShadow, Tool::InnerShadow] {
            app.set_tool(tool);
            crate::ui::tips::start_recording();
            frame(&ctx, &mut app, Vec::new());
            let seen = crate::ui::tips::recorded();
            for t in &tips {
                assert!(seen.contains(t), "{tool:?}: {t}");
            }
        }
        // A click on the second button (Inner Shadow) from the Drop
        // Shadow tool, then on the first one back.
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let mut at = egui::Rect::NOTHING;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 200.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| {
                    shadow_tool_buttons(app, ui);
                    at = ui.min_rect();
                });
            });
            out.textures_delta.clear();
            at
        };
        let click = |app: &mut App, pos: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run(app, vec![egui::Event::PointerMoved(pos)]);
            run(app, vec![button(true)]);
            run(app, vec![button(false)]);
        };
        app.set_tool(Tool::DropShadow);
        let row = run(&mut app, Vec::new());
        let side = row.height();
        let first = egui::pos2(row.left() + side / 2.0, row.center().y);
        let second = egui::pos2(row.left() + side * 1.5 + 4.0, row.center().y);
        click(&mut app, second);
        assert_eq!(app.tool, Tool::InnerShadow);
        click(&mut app, first);
        assert_eq!(app.tool, Tool::DropShadow);
    }

    /// The Common Shapes picker has an All tab listing every set at once,
    /// each under its name, besides the tab of each set (#1650).
    #[test]
    fn the_common_shapes_picker_has_an_all_tab() {
        use crate::common_shapes::{Category, CommonShape};
        let all = common_shape_sections(None);
        assert_eq!(
            all.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
            Category::ALL.to_vec()
        );
        let listed: Vec<CommonShape> = all.iter().flat_map(|(_, s)| s.clone()).collect();
        assert_eq!(listed.len(), CommonShape::ALL.len());
        assert!(CommonShape::ALL.iter().all(|s| listed.contains(s)));
        let arrows = common_shape_sections(Some(Category::Arrows));
        assert_eq!(arrows.len(), 1);
        assert!(arrows[0].1.iter().all(|s| s.category() == Category::Arrows));

        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.set_tool(crate::tools::Tool::CommonShapes);
        let popup = egui::Id::new("common_shapes_popup");
        let count = |texts: &[(String, egui::Rect)], key: &str| {
            let label = tr(key);
            texts.iter().filter(|(t, _)| *t == label).count()
        };
        frame(&ctx, &mut app, Vec::new());
        egui::Popup::open_id(&ctx, popup);
        let mut texts = Vec::new();
        for _ in 0..2 {
            texts = frame(&ctx, &mut app, Vec::new());
        }
        // The tab of the shape picked shows alone: each set's name once.
        assert_eq!(count(&texts, "shapes.all"), 1, "the All tab");
        assert_eq!(count(&texts, "shapes.arrows"), 1);
        ctx.data_mut(|d| d.insert_temp(popup, ShapeTab::All));
        for _ in 0..2 {
            texts = frame(&ctx, &mut app, Vec::new());
        }
        for c in Category::ALL {
            assert_eq!(count(&texts, c.key()), 2, "{c:?}: its tab and heading");
        }
    }

    /// A click on a shape in the Common Shapes picker picks it and leaves
    /// the picker open, to try another (#2361).
    #[test]
    fn the_common_shapes_picker_stays_open_after_a_pick() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.set_tool(crate::tools::Tool::CommonShapes);
        let popup = egui::Id::new("common_shapes_popup");
        frame(&ctx, &mut app, Vec::new());
        egui::Popup::open_id(&ctx, popup);
        let mut texts = Vec::new();
        for _ in 0..2 {
            texts = frame(&ctx, &mut app, Vec::new());
        }
        let tab = texts
            .iter()
            .find(|(t, _)| *t == tr("shapes.all"))
            .map(|(_, r)| *r)
            .expect("the All tab");
        let before = app.common_shape;
        // The grid's second thumbnail, below the tabs and the separator.
        let mut picked = false;
        for dy in [24.0, 30.0, 36.0, 42.0] {
            let at = egui::pos2(tab.left() + 17.0 + 36.0, tab.bottom() + dy);
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, &mut app, vec![button(true)]);
            frame(&ctx, &mut app, vec![button(false)]);
            frame(&ctx, &mut app, Vec::new());
            if app.common_shape != before {
                picked = true;
                break;
            }
        }
        assert!(picked, "a click on a thumbnail picks its shape");
        assert!(
            egui::Popup::is_id_open(&ctx, popup),
            "the picker stays open"
        );
    }

    /// The name asked for a shape of My shapes: typed and confirmed with
    /// Enter, it is the shape's name (#2360).
    #[test]
    fn a_shape_of_my_own_is_named_in_the_dialog() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 10.0));
        path.line_to((50.0, 10.0));
        path.line_to((30.0, 30.0));
        path.close_path();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Path { path, closed: true })
            .expect("triangle");
        app.select(vec![id]);
        assert!(app.add_selection_as_common_shape());
        let uid = app.my_shape.expect("picked");
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts = frame(&ctx, &mut app, Vec::new());
        }
        assert!(
            texts
                .iter()
                .any(|(t, _)| *t == tr("shapes.mine_name_title")),
            "the dialog asks for a name"
        );
        // The made-up name is selected: typing replaces it.
        frame(&ctx, &mut app, vec![egui::Event::Text("Badge".into())]);
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![enter(true), enter(false)]);
        frame(&ctx, &mut app, Vec::new());
        assert!(app.my_shape_naming.is_none(), "the dialog closed");
        assert_eq!(app.my_shapes.get(uid).expect("kept").name, "Badge");
        app.remove_common_shape(uid);
    }

    /// The Launch list holds the tools (Font Manager, TraceCut, the
    /// Welcome Screen) and no longer Color Management, a settings dialog
    /// kept in the Tools menu; a click on an entry opens it.
    #[test]
    fn the_launch_list_holds_the_tools_and_opens_them() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.settings.tracecut.show = true;
        for _ in 0..3 {
            frame(&ctx, &mut app, Vec::new());
        }
        egui::Popup::open_id(&ctx, egui::Id::new(("launch_menu", "standard")));
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts = frame(&ctx, &mut app, Vec::new());
        }
        let has = |key: &str| texts.iter().any(|(t, _)| *t == tr(key));
        assert!(has("menu.tools.font_manager"));
        assert!(has("menu.tools.tracecut"));
        assert!(has("menu.window.welcome_screen"));
        assert!(has("menu.tools.image_editor"));
        assert!(
            !has("menu.tools.color_management"),
            "not in the Launch list"
        );
        let at = texts
            .iter()
            .find(|(t, _)| *t == tr("menu.tools.font_manager"))
            .map(|(_, r)| r.center())
            .expect("Font Manager in the list");
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
        frame(&ctx, &mut app, vec![button(true)]);
        frame(&ctx, &mut app, vec![button(false)]);
        for _ in 0..3 {
            frame(&ctx, &mut app, Vec::new());
        }
        assert!(matches!(app.dialog, Dialog::FontManager(_)));
    }

    /// The Launch list opens the image editor on the selected picture,
    /// and greys the entry out with no picture selected.
    #[test]
    fn the_launch_list_opens_the_image_editor_on_the_picture() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let img = image::RgbaImage::from_pixel(8, 6, image::Rgba([200, 60, 60, 255]));
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(10.0, 10.0, 18.0, 16.0),
                width_px: 8,
                height_px: 6,
                png: png.into(),
                fx: None,
            })
            .expect("a layer");
        app.select(vec![]);
        let open = |app: &mut App| {
            for _ in 0..3 {
                frame(&ctx, app, Vec::new());
            }
            egui::Popup::open_id(&ctx, egui::Id::new(("launch_menu", "standard")));
            let mut texts = Vec::new();
            for _ in 0..3 {
                texts = frame(&ctx, app, Vec::new());
            }
            texts
                .iter()
                .find(|(t, _)| *t == tr("menu.tools.image_editor"))
                .map(|(_, r)| r.center())
                .expect("Image Editor in the list")
        };
        let click = |app: &mut App, at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&ctx, app, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, app, vec![button(true)]);
            frame(&ctx, app, vec![button(false)]);
            for _ in 0..3 {
                frame(&ctx, app, Vec::new());
            }
        };
        // Nothing selected: the entry does nothing.
        let at = open(&mut app);
        click(&mut app, at);
        assert!(app.pixel_edit.is_none(), "greyed out with no picture");
        // The picture selected: it opens in the image editor.
        app.select(vec![id]);
        let at = open(&mut app);
        click(&mut app, at);
        assert!(app.pixel_edit.is_some(), "the image editor is open");
    }

    /// Wrap Paragraph Text is on the bar with paragraph text alone or a
    /// picture alone selected, not only with text and an object together
    /// (#2620, discussion #2618).
    #[test]
    fn wrap_paragraph_text_shows_for_text_or_a_picture_alone() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let text = app
            .new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new("Words", "Arial", 12.0)],
                origin: tracedraw_core::Point::new(20.0, 20.0),
                frame: Some(tracedraw_core::geometry::Size::new(100.0, 60.0)),
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        let picture = app
            .new_shape(ShapeKind::Bitmap {
                rect: tracedraw_core::geometry::Rect::new(130.0, 20.0, 150.0, 40.0),
                width_px: 1,
                height_px: 1,
                png: tiny_skia::Pixmap::new(1, 1)
                    .expect("pixmap")
                    .encode_png()
                    .expect("png")
                    .into(),
                fx: None,
            })
            .expect("picture");
        let wrap = tr("context.wrap_paragraph_text");
        for (what, ids) in [("text", vec![text]), ("picture", vec![picture])] {
            app.set_tool(crate::tools::Tool::Pick);
            app.select(ids);
            frame(&ctx, &mut app, Vec::new());
            crate::ui::tips::start_recording();
            frame(&ctx, &mut app, Vec::new());
            let seen = crate::ui::tips::recorded();
            assert!(seen.contains(&wrap), "{what}: {seen:?}");
        }
    }
}
