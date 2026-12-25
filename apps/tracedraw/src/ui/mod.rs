//! UI composition, laid out: menu bar, standard toolbar,
//! property bar, toolbox on the left, docker tab strip on the right edge,
//! document tabs, rulers and canvas in the middle, navigator and colour
//! palette under the canvas, status bar at the bottom.

pub mod about;
mod about_season;
pub mod hover_open;
pub mod ai_bar;
pub mod ai_docker;
pub mod ai_generate_docker;
pub mod ai_ui;
pub mod align_docker;
pub mod assistant_docker;
pub mod arrowhead_editor;
pub mod bar_items;
pub mod barcode_wizard;
pub mod bars;
pub mod before_after;
pub mod benchmark;
pub mod bitmap_dialogs;
pub mod bitmap_preview;
pub mod brand;
pub mod btn_icons;
pub mod brush_bars;
pub mod callout_bar;
pub mod chrome;
pub mod clip_bar;
pub mod color_docker;
pub mod color_management;
pub mod color_picker;
pub mod color_styles_docker;
pub mod command_search;
pub mod comments_docker;
pub mod connector_bar;
pub mod connections;
pub mod context;
pub mod context_menu_branches;
pub mod context_menu_editor;
pub mod context_menu_filter;
pub mod context_menus;
pub mod contour_bar;
pub mod convert_colors;
pub mod coords_docker;
pub mod crop_bar;
pub mod cursors;
pub mod curve_edit;
pub mod defaults_dialog;
pub mod detached;
pub mod dialogs;
mod imposition_wizard;
pub mod dimension_bar;
pub mod distort_bar;
pub mod doc_properties;
pub mod docker_form;
pub mod form_grid;
pub mod dockers;
pub mod dockers2;
pub mod drawing_bars;
pub mod edit_fill;
pub mod effect_bars;
pub mod effect_dialog;
pub mod effect_picker;
pub mod effects_docker;
pub mod envelope_ui;
pub mod export_docker;
pub mod quick_export_docker;
pub mod extrude_bar;
pub mod field;
pub mod calendar;
pub mod flare;
pub mod impact;
pub mod contact_sheet;
pub mod collage;
pub mod serials;
pub mod fill_tool_bars;
pub mod focus_bar;
pub mod font_list;
pub mod chart_dialog;
pub mod qr_merge;
pub mod font_gallery;
pub mod font_manager;
pub mod font_sampler;
pub mod formula_dialog;
pub mod pins_dialog;
pub mod fountain_place;
pub mod fx_icons;
pub mod github_dialogs;
pub mod glyphs_docker;
pub mod gpu_hint;
pub mod hint_pics;
pub mod hints;
pub mod icon_paint;
pub mod icons;
mod keyboard_actions;
pub mod keynav;
pub mod lab_dialog;
pub mod layer_effects;
pub mod layout_options;
pub mod line_style;
pub mod macros_ui;
pub mod menu_glyphs;
pub mod menu_pics;
pub mod menus;
pub mod missing_fonts;
pub mod fx_panel;
pub mod objects_docker;
pub mod options;
pub mod options_global;
pub mod outline_pen;
pub mod overflow;
pub mod package_dialog;
pub mod palette;
pub mod palette_bars;
pub mod palette_editor;
pub mod palette_manager;
pub mod pattern_pick;
pub mod pdf_import_dialog;
pub mod pdf_pages;
pub mod pdf_password;
pub mod phone;
pub mod picture_colors;
pub mod picture_mosaic_docker;
pub mod preflight_dialog;
pub mod preview;
pub mod print_merge_docker;
pub mod print_preview;
pub mod propbar;
pub mod publish_pdf;
pub mod recolor;
pub mod replace_color;
pub mod rulers;
mod name_field;
pub mod save_as;
pub mod screen_margins;
pub mod select_same_docker;
pub mod shaping_docker;
pub mod shelf_docker;
pub mod simple;
pub mod sizes;
pub mod slider;
pub(crate) mod stars_show;
pub mod status;
pub mod help_strip;
pub mod straighten_dialog;
pub mod stretch_zones_dialog;
pub mod pixel_bar;
pub mod pixel_brush_ui;
pub mod pixel_canvas;
pub mod pixel_layers;
pub mod pixel_cmds;
pub mod pixel_icons;
pub mod pixel_menu_icons;
pub mod pixel_mode;
pub mod pixel_styles;
pub mod pixel_lights;
pub mod pixel_lotc;
pub mod symmetry_bar;
pub mod font_size_popup;
pub mod tab_focus;
pub mod table_bar;
pub mod tabs;
pub mod template_dialog;
pub mod text_bar;
pub mod text_docker;
pub mod text_field_menu;
pub mod text_path_bar;
pub mod opentype_popup;
pub mod time_tracker;
pub mod workflow;
pub mod trace_dialog;
pub mod trace_progress;
pub mod tracecut;
pub mod tracecut_cut;
pub mod tracecut_make;
pub mod tracecut_nest;
pub mod update_card;
pub mod update_progress;
// The audit reads widget names, which egui keeps only in debug builds.
#[cfg(all(test, debug_assertions))]
mod tip_audit;
pub mod tips;
pub mod toolbar;
pub mod toolbox;
pub mod transform_docker;
pub mod transform_each;
pub mod transparency_docker;
pub mod shape_gen_docker;
pub mod path_pattern_docker;
pub mod palette_gen_docker;
pub mod fill_gallery;
pub mod grid_docker;
pub mod math_shapes_docker;
pub mod symbol_scatter_docker;
pub mod frame_gen_docker;
pub mod mockup_docker;
pub mod shape3d_docker;
pub mod vector_mosaic_docker;
pub mod thanks;
pub mod welcome;
pub mod window_bars;
pub mod windows;
pub mod writing_tools;
#[cfg(test)]
mod panel_layout_tests;

use crate::app::App;
use crate::canvas;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::field::wheel_notch;
use crate::ui::tips::RichTip;
use egui::{Frame, Panel, Sense, Ui};
pub use slider::Slider;
use tracedraw_core::geometry::Point;

/// Customization > Appearance > Interface size: the size of the menus,
/// bars and panels relative to the scaling the system gives the monitor
/// the window is on, as other programs size themselves. 1 (100 %) is the
/// system's size; 0 (no choice made) is 100 % too.
///
/// With `sharp` (Customization > Appearance > Sharp interface, D#5140)
/// the size is rounded to a whole number of screen pixels per interface
/// point: on a monitor the system scales by 125 % the interface is drawn
/// one point to one pixel, so lines, icons and text fall on whole pixels
/// instead of being smoothed across two.
pub(crate) fn apply_ui_scale(ctx: &egui::Context, size: f32, sharp: bool) {
    let wanted = BASE_ZOOM * interface_size(size);
    let factor = match ctx.native_pixels_per_point() {
        Some(native) if sharp => sharp_zoom(wanted, native) / wanted,
        _ => 1.0,
    };
    SHARP_FACTOR.store(factor.to_bits(), std::sync::atomic::Ordering::Relaxed);
    let zoom = ui_zoom(size);
    if (ctx.zoom_factor() - zoom).abs() > 0.001 {
        ctx.set_zoom_factor(zoom);
    }
    // Glyphs placed at quarter pixels look soft; on whole pixels they
    // are as sharp as the font allows.
    let binning = !sharp;
    if ctx.global_style().visuals.text_options.subpixel_binning != binning {
        ctx.all_styles_mut(|s| s.visuals.text_options.subpixel_binning = binning);
    }
}

/// How much the sharp interface changes the chosen size (1 when it is
/// off), so that drawings at zoom 100 % keep their real size.
static SHARP_FACTOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// The zoom factor nearest `zoom` that gives a whole number of screen
/// pixels per point on a monitor of `native` pixels per point: at least
/// one, halves going to the smaller size.
pub(crate) fn sharp_zoom(zoom: f32, native: f32) -> f32 {
    if !(native > 0.0 && zoom > 0.0) {
        return zoom;
    }
    let pixels = ((zoom * native) - 0.01).round().max(1.0);
    pixels / native
}

/// Use the theme the preferences name, when it is not the one in use.
/// egui's own theme preference stays pinned, with the chosen theme's
/// visuals in both of its style slots, so the system's dark mode (the
/// browser's, in the browser build) never picks another style.
pub(crate) fn apply_theme(ctx: &egui::Context, id: &str) {
    let wanted = crate::theme::Theme::from_id(id);
    let pinned = ctx.options(|o| o.theme_preference) == egui::ThemePreference::Light;
    // The system's high contrast colours changed (#1412).
    let recolored = wanted == crate::theme::Theme::HighContrast && crate::theme::contrast_changed();
    if wanted != crate::theme::theme() || !pinned || recolored {
        crate::theme::set_theme(wanted);
        ctx.set_theme(egui::ThemePreference::Light);
        ctx.set_visuals_of(egui::Theme::Dark, crate::theme::visuals());
        ctx.set_visuals(crate::theme::visuals());
        // The window's own title bar follows: dark with a dark theme, light
        // with a light one, whatever the system's setting (#1920). egui's
        // own sync would follow the pinned preference above and ask for a
        // light frame at the end of the pass, so it is off.
        ctx.options_mut(|o| o.sync_window_theme = false);
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(window_theme(wanted)));
    }
}

/// The theme the window's title bar and frame take for `theme`.
pub(crate) fn window_theme(theme: crate::theme::Theme) -> egui::SystemTheme {
    if theme.is_dark() {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }
}

/// Whether a software adapter draws the window (#616): no shadows, the
/// system's pointers and paced frames then, as each frame is rasterized
/// on the CPU. Never in the browser build.
pub(crate) fn software_renderer() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::gpu::software()
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

/// The status bar's note that a software adapter draws the window: with
/// hardware acceleration off in Options that is why, and a click on the
/// note opens Options > General to turn it on; with it on, the card's own
/// driver is missing.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn note_software_renderer(app: &mut App, name: &str) {
    if app.settings.hardware_acceleration {
        app.status = crate::i18n::trf("status.software_renderer", &[("name", name)]);
    } else {
        app.status = crate::i18n::trf("status.software_renderer_off", &[("name", name)]);
        app.status_opens_options =
            Some((app.status.clone(), crate::ui::dialogs::OptionsPage::General));
    }
}

/// Shadows under menus and dialogs on or off, as the preferences say.
pub(crate) fn apply_shadows(ctx: &egui::Context, on: bool) {
    if on != crate::theme::shadows() {
        crate::theme::set_shadows(on);
        ctx.set_visuals(crate::theme::visuals());
    }
}

/// Interface sizes relative to the system's scaling, as the tests try.
#[cfg(test)]
pub(crate) const UI_SIZES: [f32; 8] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The zoom of the interface at 100 %, on every system: one interface
/// point per pixel at the system's scaling, so the measures (13 px text,
/// 20 px icons, 24 px rows) come out as drawn. It was 0.8 on macOS and in
/// the browser and 12 / 13 on Windows, to make the whole interface as
/// compact as the reference drawing program; what made that program
/// compact was its small button size, which the bars have now (Default
/// Button Size, Small at first), so the text and the menus stay at the
/// system's size (#1, #229).
pub(crate) const BASE_ZOOM: f32 = 1.0;

/// The interface size `size` relative to the system's scaling (1 is
/// 100 %): `size` itself from 50 % to 400 %, else 1.
pub(crate) fn interface_size(size: f32) -> f32 {
    if (0.5..=4.0).contains(&size) {
        size
    } else {
        1.0
    }
}

/// The zoom factor of the interface size `size`: egui multiplies the
/// monitor's own scaling by it.
pub(crate) fn ui_zoom(size: f32) -> f32 {
    let sharp = f32::from_bits(SHARP_FACTOR.load(std::sync::atomic::Ordering::Relaxed));
    BASE_ZOOM * interface_size(size) * sharp
}

/// A slider whose rail shows on the white and light grey panels. egui
/// paints slider rails with the fill of framed controls, which the theme
/// makes white for check boxes and fields; here the rail gets a thin grey
/// groove instead.
pub struct Rail<'a>(pub egui::Slider<'a>);

impl egui::Widget for Rail<'_> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        ui.scope(|ui| {
            ui.spacing_mut().slider_rail_height = 4.0;
            ui.visuals_mut().widgets.inactive.bg_fill = Tokens::slider_rail();
            ui.add(self.0)
        })
        .inner
    }
}

/// The drawing's name for the window title: the tab's title with the
/// file's whole path in place of its bare name, so where the drawing is
/// kept can be read there and the status bar need not say it (#1126).
/// What the tab adds to the name stays (the star of unsaved changes, the
/// number of a second window). A drawing not saved yet keeps its name.
pub(crate) fn titled_with_path(tab_title: &str, file: Option<&std::path::Path>) -> String {
    let Some(path) = file else {
        return tab_title.to_string();
    };
    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
        return tab_title.to_string();
    };
    match tab_title.strip_prefix(stem.as_str()) {
        Some(rest) if !stem.is_empty() => format!("{}{rest}", path.display()),
        _ => tab_title.to_string(),
    }
}

/// Set the window title (the page title in a browser) when it changes.
fn set_window_title(ctx: &egui::Context, title: String) {
    let id = egui::Id::new("tracedraw_window_title");
    if ctx.data(|d| d.get_temp::<String>(id)).as_deref() == Some(title.as_str()) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, title.clone()));
    #[cfg(not(target_arch = "wasm32"))]
    ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    #[cfg(target_arch = "wasm32")]
    crate::web::set_title(&title);
}

pub fn root(app: &mut App, ui: &mut Ui) {
    // The thank-you for the stars on GitHub, replayed from Help > About,
    // takes this frame's keys and clicks while it plays.
    stars_show::begin(ui.ctx());
    let steps = app.step_merge_start();
    // The Color Eyedropper's sample of the window's pixels (#3040).
    app.screen_sample_frame(ui.ctx());
    // Shift pressed and let go alone switches the Colour Eyedropper
    // between Select and Apply (#4723).
    app.eyedropper_shift_tap_frame(ui.ctx());
    // Tab and Shift+Tab stay in the window that has the focus (#1258).
    tab_focus::begin(ui.ctx());
    // The interface keeps inside the screen's safe area: clear of the
    // camera cutout and the rounded corners (#1917, screen_margins.rs).
    let content = ui.ctx().content_rect();
    if content != ui.ctx().viewport_rect() {
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            root_frame(app, ui)
        });
    } else {
        root_frame(app, ui);
    }
    // The drawings in windows of their own (#2904).
    let ctx = ui.ctx().clone();
    detached::show(app, &ctx);
    // Sample from Screen: a cover over everything takes the next click.
    app.screen_pick_cover(&ctx);
    if stars_show::show(&ctx) {
        app.open_url(env!("CARGO_PKG_REPOSITORY"));
    }
    // An import that asked a question first goes where it was placed.
    app.finish_waiting_import_placement();
    // The next of several files picked with File > Import (#2695).
    app.advance_import_queue();
    // The next file dropped while an import was asking (#5883).
    app.advance_drop_queue();
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    crate::bitmap_return::show(app, ui.ctx());
    keynav::end_frame(ui.ctx());
    tab_focus::end(ui.ctx());
    // The steps a number field made one after another are one undo step.
    let time = ui.ctx().input(|i| i.time);
    app.step_merge_end(steps, time);
    // The copies of the last Duplicate deselected: the next one takes the
    // offset again (#1494).
    app.forget_duplicate_unless_selected();
    // A fill or an outline dragged in a colour picker ends with the
    // button (after this frame's last change).
    if !ui.ctx().input(|i| i.pointer.any_down()) {
        app.end_live_fill();
        app.end_live_stroke();
    }
}

/// Tab with nothing of the window focused belongs to the drawing: it
/// types a tab in the text being edited, goes to the next table cell,
/// object or node. egui would also give the focus to the window's first
/// widget (a field of the bars), which then took the keys typed after
/// the tab (#1667). That move is called off before any widget is drawn.
/// A dialog keeps its own Tab order (`chrome::keep_tab_in`), and a
/// focused field passes the focus on as usual.
fn keep_tab_on_the_drawing(app: &App, ctx: &egui::Context) {
    if app.show_welcome
        || !matches!(app.dialog, crate::ui::dialogs::Dialog::None)
        || app.macros.modal()
        || ctx.memory(|m| m.focused()).is_some()
    {
        return;
    }
    let tab = ctx.input(|i| {
        i.raw.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: egui::Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.any() || modifiers.shift_only()
            )
        })
    });
    if tab {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
}

fn root_frame(app: &mut App, ui: &mut Ui) {
    // A browser wheel notch scrolls as far as on the desktop (#1406).
    crate::ui::field::scale_web_scroll(ui.ctx());
    // The rest of a notch a number field took scrolls nothing (#783).
    crate::ui::field::hold_taken_wheel(ui.ctx());
    // Dockers set their canvas previews again each frame they are shown;
    // the document palette says where it is when it is drawn.
    app.docker_preview.clear();
    app.step_preview_shown = false;
    app.doc_palette_rect = None;
    app.color_styles_rect = None;
    app.objects_layer_rows.clear();
    app.objects_docker_rect = None;
    app.palette_strip_rects.clear();
    app.parked_spots_prev = std::mem::take(&mut app.parked_spots);
    app.docker_preview_point = None;
    let ctx = ui.ctx().clone();
    // Pixels are measured at the active drawing's resolution, distances
    // at its drawing scale.
    crate::app::set_pixel_dpi(app.document_dpi());
    crate::app::set_drawing_scale(app.doc().metadata.rulers.world_per_page());
    // A phone's screen gets the phone layout (#1301).
    phone::update(&ctx);
    // Options > Tools > Curves: palm rejection on Android (#1832).
    crate::palm::set_enabled(app.settings.curves.pen_ignores_hand);
    crate::theme::set_button_sizes(app.settings.button_size, app.settings.toolbox_button_size);
    apply_theme(&ctx, &crate::settings::effective_theme(&app.settings));
    // After the theme, which sets the text options anew.
    apply_ui_scale(
        &ctx,
        crate::settings::effective_ui_size(&app.settings),
        app.settings.sharp_ui,
    );
    apply_shadows(&ctx, app.settings.ui_shadows && !software_renderer());
    // Customization > Appearance > Translucent menus.
    crate::theme::set_menu_opacity(
        app.settings
            .translucent_menus
            .then_some(app.settings.menu_opacity),
    );
    // Said once in the status bar: a software adapter draws the window.
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(name) = crate::gpu::take_software_note() {
        note_software_renderer(app, &name);
    }
    // Slow frames on the CPU with a graphics card idle: a hint once a run
    // to turn hardware acceleration on.
    #[cfg(not(target_arch = "wasm32"))]
    gpu_hint::update(app, &ctx);
    // Said once: the last start showed no window, so this one draws with
    // the next renderer; a click opens Options to choose again (#1999).
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(name) = crate::gpu::take_fallback_note() {
        app.status = crate::i18n::trf("status.renderer_fell_back", &[("name", name)]);
        app.status_opens_options =
            Some((app.status.clone(), crate::ui::dialogs::OptionsPage::General));
    }
    crate::ui::icons::set_colored(app.settings.colored_icons);
    crate::ui::color_docker::set_rgb_through_profile(app.settings.rgb_viewer_through_profile);
    crate::ui::dockers::set_arrows_drawn(app.settings.arrowheads_drawn);
    crate::ui::field::set_drag_on_box(app.settings.drag_number_boxes);
    crate::ui::field::set_tall_fields(app.settings.tall_number_boxes);
    crate::ui::propbar::set_alt_node_pics(app.settings.alt_node_icons);
    crate::ui::field::set_value_bars(app.settings.value_bars);
    crate::ui::field::set_graduated(app.settings.graduated_sliders);
    crate::ui::help_strip::begin_frame(app.settings.help_strip);
    crate::ui::propbar::set_names_above(app.settings.propbar_names_above);
    menus::invoke::set_bindings(&app.settings.shortcuts);
    menus::set_command_icons(&app.settings.command_icons);
    // F1: the Help page of the open dialog, the docker or the tool.
    if app.shortcut_editor.capture.is_none() {
        crate::help::handle_f1(app, &ctx);
    }
    // Clones take up what the last frame changed on their masters.
    app.sync_object_clones();
    keep_tab_on_the_drawing(app, &ctx);
    // The menu bar and an open menu or list take their keys first, so
    // that the arrows never nudge the drawing then (#1839).
    // The preview owns its keys until it returns to the drawing.
    // One Undo memory budget for all the open drawings (#5006).
    app.share_undo_budget();
    // A bar button's shortcut no property bar ran (#5040): the bar is
    // hidden.
    if let Some(id) = crate::ui::propbar::age_bar_command() {
        app.status = crate::i18n::trf(
            "status.command_unavailable",
            &[("name", &crate::ui::propbar::bar_command_name(&id))],
        );
    }
    if !app.fullscreen_preview {
        keynav::frame(&ctx, app.shortcut_editor.capture.is_some());
        app.keyboard(&ctx);
    }
    // A menu command run by a shortcut of the user's.
    if let Some(cmd) = app.pending_command.take() {
        if !menus::run_command(app, &ctx, &cmd) {
            app.status = crate::i18n::trf("status.command_unavailable", &[("name", &tr(&cmd))]);
        }
    }

    let doc_name = if app.has_document() && !app.show_welcome {
        titled_with_path(&app.document_tab_title(app.active_doc), app.file.as_deref())
    } else {
        tr("welcome.title")
    };
    set_window_title(&ctx, format!("方寸 Draw - {doc_name}"));

    // Leaving the page with unsaved drawings: the browser asks first.
    #[cfg(target_arch = "wasm32")]
    crate::web::backups::set_unsaved(app.has_unsaved());
    // Closing the window with unsaved drawings asks about each first.
    #[cfg(not(target_arch = "wasm32"))]
    {
        // So does a quit of the application on macOS (Command+Q, the
        // application menu's and the Dock's Quit), which AppKit carries
        // out without closing the window (#1669).
        #[cfg(target_os = "macos")]
        crate::system_quit::SYSTEM_QUIT.frame(app);
        let close_asked = ctx.input(|i| i.viewport().close_requested()) && !app.quit_now;
        // While Print Preview fills the window, its close button sits
        // where the window's is: closing the window closes the preview
        // first, back to the Print dialog when it came from there (#4531).
        if close_asked && crate::ui::print_preview::close_on_window_close(app) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if close_asked && !app.dirty_documents().is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            app.request_exit();
        }
        if app.quit_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    // With no drawing open the Welcome Screen shows, unless its tab was
    // closed: then the workspace stays empty (#1081).
    if !app.has_document() && !app.settings.welcome_tab_closed {
        app.show_welcome = true;
    }
    // Files dropped on the window, and what a drop would do while they
    // are dragged over it.
    app.take_dropped_files(&ctx);
    app.draw_drop_hint(&ctx);
    app.drop_question_window(&ctx);
    // Options > Display > Show tooltips.
    let delay = if app.settings.show_tooltips {
        0.5
    } else {
        f32::INFINITY
    };
    if ctx.global_style().interaction.tooltip_delay != delay {
        ctx.all_styles_mut(|s| s.interaction.tooltip_delay = delay);
    }
    // Options > Display > Open lists on hover.
    crate::ui::hover_open::set_enabled(&ctx, app.settings.hover_opens_lists);
    // Combo box lists as tall as the window allows before they scroll
    // (#3492).
    let room = crate::ui::keynav::list_height(ctx.content_rect().height());
    if ctx.global_style().spacing.combo_height != room {
        ctx.all_styles_mut(|s| s.spacing.combo_height = room);
    }
    // Session recovery: this session's marker, and what one that ended
    // without closing left. An idle window still checks in, with a frame
    // a minute, so another window never takes it for gone.
    app.session_tick(crate::recovery::now_secs());
    // Help > Benchmark started TraceDraw again with or without the
    // graphics card: its test runs again in this start.
    if app.settings.benchmark_resume.is_some()
        && matches!(app.dialog, crate::ui::dialogs::Dialog::None)
    {
        crate::ui::benchmark::resume(app);
    }
    if app.session.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_secs(
            crate::recovery::HEARTBEAT_SECS,
        ));
    }
    if app.debug_tick() {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    // VBA macros: their requests, dialogs, forms and editor.
    macros_ui::frame(app, &ctx);
    // Print Merged Document's drawing goes once its printing is over.
    app.close_printed_merge();
    // A print on its way to a printer (#810).
    if app.poll_print_job() {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
    // Help > Updates, once a day.
    app.update_tick(crate::recovery::now_secs(), Some(ctx.clone()));
    // Options > Save > Auto-backup.
    if app.auto_backup_tick(web_time::Instant::now()) {
        app.status = tr("status.auto_backup_saved");
    }
    // The open drawings keep their files (Windows, #2130).
    app.sync_file_holds();
    // The Time Tracker's clock: while it counts, a frame a second keeps it
    // going (and its display current).
    let (now, input) = ctx.input(|i| (i.time, crate::time_tracker::is_user_input(&i.events)));
    if app.time_tracker_frame(now, input) {
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
    }

    if app.fullscreen_preview {
        preview::fullscreen(app, ui);
        return;
    }
    if app.print_preview.is_some() {
        print_preview::show(app, ui);
        return;
    }

    let menu_bar = Panel::top("menu_bar")
        .frame(
            Frame::new()
                .fill(Tokens::menu_bar())
                .inner_margin(egui::Margin::symmetric(0, 1)),
        )
        .exact_size(24.0)
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| {
            // A right click on the bar's empty part opens the toolbars'
            // menu, as on the other bars (discussion #3918). Under the
            // titles, which take their own clicks.
            let empty = ui.interact(
                ui.max_rect(),
                egui::Id::new("menu_bar_background"),
                egui::Sense::click(),
            );
            crate::ui::bars::menu_bar_menu(app, &empty);
            // Minimize, Maximize and Close at the right end, and the empty
            // part of the bar as a title bar, when turned on (#2574).
            let menus = |app: &mut App, ui: &mut Ui| {
                if app.pixel_edit.is_some() {
                    pixel_mode::menu_bar(app, ui)
                } else {
                    menus::menu_bar(app, ui)
                }
            };
            if !crate::window_buttons::shown(app) {
                menus(app, ui);
                return;
            }
            let full = ui.max_rect();
            let split = full.right() - crate::window_buttons::WIDTH;
            let left = egui::Rect::from_min_max(full.min, egui::pos2(split, full.bottom()));
            let right = egui::Rect::from_min_max(egui::pos2(split, full.top()), full.max);
            let field_id = egui::Id::new(command_search::FIELD_RECT);
            ui.ctx().data_mut(|d| d.remove::<egui::Rect>(field_id));
            ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| menus(app, ui));
            // The bar takes the whole width it is given: the empty part
            // starts after its last title. Taken from the bar's width it
            // was always empty, so the bar never moved the window (#3134).
            let used = ui
                .ctx()
                .data(|d| {
                    d.get_temp::<(Vec<egui::Rect>, usize)>(egui::Id::new(menus::MENU_BAR_LAYOUT))
                })
                .and_then(|(titles, _)| titles.iter().map(|r| r.right()).reduce(f32::max))
                .unwrap_or(left.left())
                .clamp(left.left(), split);
            // The Find Functions field stands at the end of that part:
            // the title area stops before it. Laid over the field, it took
            // the field's clicks (#5684).
            let end = ui
                .ctx()
                .data(|d| d.get_temp::<egui::Rect>(field_id))
                .map_or(split, |f| f.left().clamp(used, split));
            let gap = egui::Rect::from_min_max(
                egui::pos2(used, full.top()),
                egui::pos2(end, full.bottom()),
            );
            crate::window_buttons::title_area(ui, gap);
            ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
                crate::window_buttons::show(app, ui)
            });
        })
        .response
        .rect;
    tab_focus::set_menu_bar(&ctx, menu_bar);
    crate::frame_mark("the menus");
    // The bars, where the layout puts them (see bars.rs). Outer panels
    // come first: the status bar (at the very bottom, or right under the
    // menu bar), then the toolbars, then the palettes and the toolbox.
    let bars_layout = app.settings.bars.clone();
    use bars::{Bar, Dock};
    let side = |panel: Panel, size: f32| {
        panel
            .exact_size(size)
            .resizable(false)
            .show_separator_line(false)
    };
    let status_dock = bars_layout.dock(Bar::Status);
    let status_panel = |app: &mut App, ui: &mut Ui, panel: Panel| {
        panel
            .frame(Frame::new().fill(Tokens::panel()))
            .exact_size(status::BAR_H)
            .show_separator_line(false)
            .show(ui, |ui| {
                bars::background(app, ui, Bar::Status);
                status::status_bar(app, ui)
            });
    };
    if app.show_status_bar && status_dock == Dock::Top {
        status_panel(app, ui, Panel::top("status_bar"));
    }
    // The toolbars along the top, in rows (a 36 px band for the standard
    // toolbar, 53 px for the property bar, each closed by a light line),
    // several side by side in a row where they were put (#837, #855).
    app.bar_rows.clear();
    app.palette_bands.clear();
    app.side_marks.clear();
    bars::docked_rows(app, ui, Dock::Top);
    if app.show_status_bar && status_dock == Dock::Bottom {
        status_panel(app, ui, Panel::bottom("status_bar"));
    }
    bars::docked_rows(app, ui, Dock::Bottom);

    // The default palette at the window's edge lies outermost (a row
    // inside the toolbars, a column outside the toolbox and the dockers);
    // between a side's two docker columns it comes after the column at
    // the edge; beside the drawing it comes after the dockers, between
    // them and the drawing (at the bottom by default). The document
    // palette is a row under the drawing window (over it when the
    // palette is docked at the top).
    let palette_frame = Frame::new().fill(Tokens::panel());
    let (palette_dock, palette_spot) = bars_layout.palette_place();
    let palette_beside = palette_spot == bars::PaletteSpot::Beside;
    let palette_edge = palette_spot == bars::PaletteSpot::Edge;
    let show_palette = app.settings.palette.show_palette;
    // A document palette taken out into a bar of its own shows there, not
    // in the row as well. Hiding the default palette leaves it shown.
    // The image editing mode keeps no colours with the drawing.
    let show_doc_palette = app.settings.palette.show_document
        && !app.extra_palettes.iter().any(|r| r.document)
        && app.pixel_edit.is_none();
    // Palette bars lie at the places `BarSlot` names along each side,
    // from the edge inwards; each bar drawn at a side is noted for the
    // drops of a dragged palette bar beside it (`palette_bars::side_target`).
    use crate::settings::BarSlot;
    let bars_at = |app: &mut App, ui: &mut Ui, docks: [Dock; 2], slot: BarSlot| {
        for d in docks {
            palette_bars::docked(app, ui, d, slot);
        }
    };
    const ROWS: [Dock; 2] = [Dock::Top, Dock::Bottom];
    const COLUMNS: [Dock; 2] = [Dock::Left, Dock::Right];
    bars_at(app, ui, ROWS, BarSlot::Outer);
    if show_palette && !palette_beside && palette_dock.horizontal() {
        let r = palette_rows(app, ui, palette_dock == Dock::Top, palette_frame);
        palette_bars::mark_bar(app, palette_dock, r);
    }
    bars_at(app, ui, ROWS, BarSlot::AfterPalette);
    bars_at(app, ui, COLUMNS, BarSlot::Outer);
    if palette_edge && matches!(palette_dock, Dock::Left | Dock::Right) {
        let panel = |id: &'static str| {
            if palette_dock == Dock::Left {
                Panel::left(id)
            } else {
                Panel::right(id)
            }
        };
        if show_palette {
            let r = side(
                panel("palette"),
                palette::thickness(app, palette::Row::Main),
            )
            .frame(palette_frame)
            .show(ui, |ui| palette::palette_column(app, ui))
            .response
            .rect;
            palette_bars::mark_bar(app, palette_dock, r);
        }
    }
    // The palette bars docked at the left or the right: by default
    // columns at the window's edge, inside the default palette there.
    bars_at(app, ui, COLUMNS, BarSlot::AfterPalette);

    // The toolbox: a column on a side, a row along the top or the bottom.
    if app.show_toolbox {
        let dock = bars_layout.dock(Bar::Toolbox);
        let frame = Frame::new()
            .fill(Tokens::panel())
            .inner_margin(if dock.horizontal() {
                egui::Margin::symmetric(0, 3)
            } else {
                egui::Margin::symmetric(3, 0)
            });
        // A row along the top or the bottom comes after the dockers.
        let panel = match dock {
            Dock::Left => Some(Panel::left("toolbox")),
            Dock::Right => Some(Panel::right("toolbox")),
            _ => None,
        };
        if let Some(panel) = panel {
            let r = panel
                .exact_size(toolbox::column_width(app))
                .resizable(false)
                .frame(frame)
                .show(ui, |ui| toolbox::toolbox(app, ui, dock))
                .response
                .rect;
            palette_bars::mark_bar(app, dock, r);
        }
    }
    // Toolbars the user made docked at a side: columns inside the toolbox.
    bars::docked_columns(app, ui);
    bars_at(app, ui, COLUMNS, BarSlot::AfterToolbox);

    // The docker columns: the default one at the right (right-to-left
    // languages mirror the workspace: it sits on the left), the other at
    // the other side, each a tab strip and, when open, the docker in
    // front. The other column exists only while it holds a docker. Each
    // side can hold a second column, between its column at the edge and
    // the drawing, and the palette can lie between the two. Where the
    // columns are is kept for the frame (`dockers::DOCKER_COLUMNS`), for
    // the drop bands of a dragged docker or palette.
    crate::frame_mark("the bars");
    app.reconcile_dockers();
    use crate::app::DockerPlace;
    let mut columns: Vec<(DockerPlace, egui::Rect)> = Vec::new();
    for place in [DockerPlace::Right, DockerPlace::Left] {
        let at_left = dockers::strip_at_left(place);
        let side = if at_left { Dock::Left } else { Dock::Right };
        if place == DockerPlace::Right || !app.left_dockers.is_empty() {
            let r = docker_column(app, ui, place, at_left);
            palette_bars::mark_bar(app, side, r);
            columns.push((place, r));
        }
        if show_palette && palette_spot == bars::PaletteSpot::Between && palette_dock == side {
            let r = palette_columns(app, ui, at_left, palette_frame);
            palette_bars::mark_bar(app, side, r);
        }
        let inner = place.inner();
        if !app.docker_column(inner).0.is_empty() {
            let r = docker_column(app, ui, inner, at_left);
            palette_bars::mark_bar(app, side, r);
            columns.push((inner, r));
        }
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(dockers::DOCKER_COLUMNS), columns));
    crate::frame_mark("the dockers");
    bars_at(app, ui, COLUMNS, BarSlot::Inner);

    if show_palette && palette_beside && matches!(palette_dock, Dock::Left | Dock::Right) {
        let r = palette_columns(app, ui, palette_dock == Dock::Left, palette_frame);
        palette_bars::mark_bar(app, palette_dock, r);
    }
    bars_at(app, ui, COLUMNS, BarSlot::Drawing);

    if app.show_toolbox && bars_layout.dock(Bar::Toolbox).horizontal() {
        let dock = bars_layout.dock(Bar::Toolbox);
        let panel = if dock == Dock::Top {
            Panel::top("toolbox")
        } else {
            Panel::bottom("toolbox")
        };
        let r = panel
            .exact_size(Tokens::tool_button() + 6.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(Tokens::panel())
                    .inner_margin(egui::Margin::symmetric(0, 3)),
            )
            .show(ui, |ui| toolbox::toolbox(app, ui, dock))
            .response
            .rect;
        palette_bars::mark_bar(app, dock, r);
    }
    bars_at(app, ui, ROWS, BarSlot::AfterToolbox);
    // The palettes as rows under (or over) the drawing window; the
    // document palette is always a row.
    {
        let panel = |id: &'static str| {
            if palette_dock == Dock::Top {
                Panel::top(id)
            } else {
                Panel::bottom(id)
            }
        };
        if show_doc_palette {
            let r = side(
                panel("document_palette"),
                palette::thickness(app, palette::Row::Document),
            )
            .frame(palette_frame)
            .show(ui, |ui| palette::document_palette_row(app, ui))
            .response
            .rect;
            let d = if palette_dock == Dock::Top {
                Dock::Top
            } else {
                Dock::Bottom
            };
            palette_bars::mark_bar(app, d, r);
        }
        bars_at(app, ui, ROWS, BarSlot::Inner);
        if show_palette && palette_beside && palette_dock.horizontal() {
            let r = palette_rows(app, ui, palette_dock == Dock::Top, palette_frame);
            palette_bars::mark_bar(app, palette_dock, r);
        }
    }
    // The palette bars docked along the top or the bottom: by default
    // rows beside the drawing, inside the default palette there.
    bars_at(app, ui, [Dock::Bottom, Dock::Top], BarSlot::Drawing);
    // The AI prompt bar, over the palette rows, while a service is set up.
    if ai_bar::visible(app) {
        side(Panel::bottom("ai_prompt_bar"), ai_bar::BAR_H)
            .frame(
                Frame::new()
                    .fill(Tokens::panel())
                    .inner_margin(egui::Margin::symmetric(0, 2)),
            )
            .show_separator_line(true)
            .show(ui, |ui| ai_bar::ai_bar(app, ui));
    }
    palette::popups(app, &ctx);

    // Floating bars over the window, and a bar being moved; the floating
    // dockers and a docker being moved likewise.
    bars::floating_bars(app, &ctx);
    let room = ui.available_rect_before_wrap();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(bars::DRAWING_ROOM), room));
    palette_bars::floating(app, &ctx);
    bars::drag_overlay(app, &ctx, 24.0);
    palette_bars::drag_overlay(app, &ctx, 24.0);
    bar_items::drop_overlay(app, &ctx);
    dockers::floating_dockers(app, &ctx);
    dockers::drag_overlay(app, &ctx, 24.0);
    // A set spacing being adjusted in a docker no longer shown goes back.
    align_docker::settle_gap(app);

    // Document tabs above the rulers.
    // The tabs' blue line is the strip's lower edge: no separator and no
    // gap between it and the rulers.
    // The image editing mode shows the picture alone, without the tabs.
    if app.pixel_edit.is_none() {
        Panel::top("document_tabs")
            .frame(Frame::new().fill(crate::theme::Tokens::tab_strip()))
            .show_separator_line(false)
            .show(ui, |ui| tabs::document_tabs(app, ui));
    }

    if app.show_welcome {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Tokens::panel()))
            .show(ui, |ui| welcome::welcome_screen(app, ui));
        update_card::show(app, &ctx);
        command_search::show(app, &ctx);
        crate::ui::workflow::window(app, &ctx);
        dialogs::show(app, &ctx);
        return;
    }
    // The Welcome Screen closed and no drawing open: an empty workspace.
    if !app.has_document() {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Tokens::panel()))
            .show(ui, |_| {});
        update_card::show(app, &ctx);
        command_search::show(app, &ctx);
        crate::ui::workflow::window(app, &ctx);
        dialogs::show(app, &ctx);
        return;
    }
    if app.page_sorter && !app.multipage {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Tokens::panel()))
            .show(ui, |ui| preview::page_sorter(app, ui));
        update_card::show(app, &ctx);
        command_search::show(app, &ctx);
        crate::ui::workflow::window(app, &ctx);
        dialogs::show(app, &ctx);
        return;
    }

    egui::CentralPanel::default()
        .frame(Frame::NONE)
        .show(ui, |ui| {
            let full = ui.available_rect_before_wrap();
            if app.pixel_edit.is_some() {
                pixel_mode::canvas(app, ui, full);
            } else if app.window_layout != windows::WindowLayout::Tabs && !app.docs.is_empty() {
                windows::arranged(app, ui, full);
            } else if detached::is_detached(app, app.active_doc) {
                // The active drawing is in its own window (#2904): this
                // one shows its own drawing as it was left.
                main_window_parked(app, ui, full);
            } else {
                drawing_window(app, ui, full);
            }
        });
    crate::frame_mark("the drawing");

    if app.has_document() && !app.show_welcome {
        symmetry_bar::show(app, &ctx);
        font_size_popup::show(app, &ctx);
        pixel_bar::show(app);
        clip_bar::show(app, &ctx);
        focus_bar::show(app, &ctx);
        effect_picker::show(app, &ctx);
        crate::sprayer_presets::library_window(app, &ctx);
        crate::cut_tools::grid_cut_window(app, &ctx);
        crate::cut_tools::sector_cut_window(app, &ctx);
        crate::perspective_draw::show_bar(app, &ctx);
    }
    update_card::show(app, &ctx);
    command_search::show(app, &ctx);
    // Tools > Workflow: a window beside the main window, not a dialog
    // (#5144); a dialog opened after it blocks it with the rest.
    crate::ui::workflow::window(app, &ctx);
    dialogs::show(app, &ctx);
    // A change this frame made to a master shows on its clones at once.
    let before = app.engine.revision();
    app.sync_object_clones();
    if app.engine.revision() != before {
        ctx.request_repaint();
    }
}

/// The docker column at `place` (its side's edge at the left when
/// `at_left`): the tab strip and, while open, the docker in front, a
/// panel the user can widen or narrow. Returns where it lies.
fn docker_column(
    app: &mut App,
    ui: &mut Ui,
    place: crate::app::DockerPlace,
    at_left: bool,
) -> egui::Rect {
    use crate::app::DockerPlace;
    let id = match place {
        DockerPlace::Left => ("docker_tabs_left", "dockers_left"),
        DockerPlace::RightInner => ("docker_tabs_inner", "dockers_inner"),
        DockerPlace::LeftInner => ("docker_tabs_left_inner", "dockers_left_inner"),
        _ => ("docker_tabs", "dockers"),
    };
    let panel = |id: &'static str| {
        if at_left {
            Panel::left(id)
        } else {
            Panel::right(id)
        }
    };
    let mut rect = panel(id.0)
        .exact_size(dockers::STRIP_W)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(crate::theme::Tokens::tab_strip()))
        .show(ui, |ui| dockers::tab_strip(app, ui, place))
        .response
        .rect;
    let (_, _, shown) = app.docker_column(place);
    if shown {
        // On a phone the docker is a sheet over the whole room beside its
        // tab strip: a column beside the drawing left neither room
        // enough (#1301).
        let sheet = phone::phone();
        let panel = if sheet {
            panel(id.1)
                .exact_size(ui.available_width().max(dockers::STRIP_W))
                .resizable(false)
        } else {
            panel(id.1).default_size(340.0).resizable(true)
        };
        let r = panel
            .frame(Frame::new().fill(crate::theme::Tokens::field()))
            .show(ui, |ui| dockers::dockers(app, ui, place))
            .response
            .rect;
        rect = rect.union(r);
    }
    rect
}

/// The default palette as a row, at the top or the bottom of the room
/// left (the palette bars come in `palette_bars::docked`).
fn palette_rows(app: &mut App, ui: &mut Ui, top: bool, frame: Frame) -> egui::Rect {
    let panel = |id: egui::Id| {
        if top {
            Panel::top(id)
        } else {
            Panel::bottom(id)
        }
    };
    panel(egui::Id::new("palette"))
        .exact_size(palette::thickness(app, palette::Row::Main))
        .resizable(false)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| palette::palette_row(app, ui))
        .response
        .rect
}

/// The default palette as a column, at the left or the right of the room
/// left.
fn palette_columns(app: &mut App, ui: &mut Ui, left: bool, frame: Frame) -> egui::Rect {
    let panel = |id: egui::Id| {
        if left {
            Panel::left(id)
        } else {
            Panel::right(id)
        }
    };
    panel(egui::Id::new("palette"))
        .exact_size(palette::thickness(app, palette::Row::Main))
        .resizable(false)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| palette::palette_column(app, ui))
        .response
        .rect
}

/// Points of egui's smoothed scroll delta that one wheel notch in
/// `unit` adds up to: egui turns a line into `line_speed` points and a
/// page into the window's height. On the desktop a notch stays at
/// `line_speed` points whatever the unit, as before; in the browser
/// it is the browser's notch in points (#1016).
fn smooth_wheel_notch(unit: egui::MouseWheelUnit, line_speed: f32, height: f32, web: bool) -> f32 {
    let points = match (unit, web) {
        (_, false) => line_speed,
        (egui::MouseWheelUnit::Line, true) => wheel_notch(unit, web) * line_speed,
        (egui::MouseWheelUnit::Point, true) => wheel_notch(unit, web),
        (egui::MouseWheelUnit::Page, true) => wheel_notch(unit, web) * height,
    };
    points.max(1.0)
}

/// The main window's drawing while the active one is in a window of its
/// own (#2904): its page as its view left it; a click makes it active.
fn main_window_parked(app: &mut App, ui: &mut Ui, full: egui::Rect) {
    match detached::main_doc(app) {
        Some(m) => {
            let resp = ui.interact(full, egui::Id::new("main_window_parked"), Sense::click());
            windows::paint_parked(app, ui, m, full);
            if resp.clicked() {
                app.switch_document(m);
            }
        }
        None => {
            ui.painter().rect_filled(full, 0.0, Tokens::panel());
        }
    }
}

/// The active drawing's window in `full`: rulers, the canvas with its
/// tools, scrollbars, the page tabs and the navigator.
pub(crate) fn drawing_window(app: &mut App, ui: &mut Ui, full: egui::Rect) {
    let ruler = if app.show_rulers { Tokens::RULER } else { 0.0 };
    let sb = window_bars::BAR;
    // Without scrollbars (View > Scrollbars off, #1344) the drawing takes
    // the vertical bar's room; the bottom row keeps the page tabs.
    let vbar = if app.settings.show_scrollbars {
        sb
    } else {
        0.0
    };
    let canvas_rect = egui::Rect::from_min_max(
        full.min + egui::vec2(ruler, ruler),
        full.max - egui::vec2(vbar, sb),
    );
    app.canvas_rect = canvas_rect;
    app.anchor_view(canvas_rect.min);
    crate::window_drop::note_active(app, ui.ctx());

    if app.fit_pending {
        app.view.fit(app.fit_rect(), canvas_rect);
        app.fit_pending = false;
        if std::mem::take(&mut app.open_view_pending) {
            app.apply_open_view(canvas_rect);
        }
    }

    if app.command_search.locate_in.take() == Some(app.engine.instance())
        && assistant_docker::enabled(app)
        && !app.selection.is_empty()
    {
        app.zoom_to_selection();
    }

    let response = ui.allocate_rect(canvas_rect, Sense::click_and_drag());
    let painter = ui.painter_at(canvas_rect);

    // Wheel: with the default setting the wheel zooms about the
    // pointer, Ctrl+wheel and Shift+wheel scroll horizontally (Ctrl+wheel
    // zooms with Ctrl+wheel zooms ticked, #3473) and
    // Alt+wheel vertically (#3087); with the scroll setting the wheel scrolls,
    // Shift+wheel horizontally and Ctrl+wheel zooms. Pinch zooms.
    // Edit Fill and Outline Pen leave the wheel to the drawing outside
    // them, so it can be zoomed to see the change; nothing else of the
    // drawing takes the pointer meanwhile (#1035). So does a bitmap
    // effect's dialog, whose effect shows on the drawing (#2799).
    let wheel_through_dialog = matches!(
        app.dialog,
        crate::ui::dialogs::Dialog::EditFill(_)
            | crate::ui::dialogs::Dialog::OutlinePen(_)
            | crate::ui::dialogs::Dialog::Effect(_)
    ) && ui.ctx().pointer_hover_pos().is_some_and(|p| {
        canvas_rect.contains(p) && crate::ui::chrome::over_modal_blocker(ui.ctx(), p)
    });
    if response.hovered() || wheel_through_dialog {
        let line = ui.ctx().options(|o| o.input_options.line_scroll_speed);
        let height = ui.ctx().content_rect().height();
        let web = crate::ui::field::web_wheel();
        // The wheel zoom's notches this frame, from the raw events: those
        // of a wheel glide (#1648), those of a touchpad (fine steps, as
        // egui leaves unsmoothed) apply at once.
        let mut zoom_glide_notches = 0.0f32;
        let mut zoom_now_notches = 0.0f32;
        // The wheel's own turn in points: egui takes Ctrl+wheel for a
        // zoom and gives no scroll for it.
        let mut wheel_points = egui::Vec2::ZERO;
        // Whether this frame's wheel turned in notches (a mouse wheel),
        // not in a touchpad's fine steps, and whether it held a pinch.
        let mut wheel_notched = false;
        let mut pinched = false;
        // Options > Zoom/Pan > "Wheel notches zoom, smooth scrolling pans"
        // (#5474): a touchpad's or smooth-scrolling mouse's fine steps
        // (point units) pan while the wheel's notches zoom. Off at first.
        let pixel_pans = app.settings.wheel_zooms && app.settings.smooth_scroll_pans;
        let mut pixel_pan = egui::Vec2::ZERO;
        // Where the system marks a touchpad's scrolls with a start and an
        // end (macOS), fine steps sent outside such a gesture come from a
        // mouse that scrolls in fine steps, and zoom as a wheel does: with
        // the option on, such a mouse panned and could not zoom any more
        // (#5474). Until a start is seen (systems that mark none), every
        // fine step is taken as a touchpad's. Kept: (a start seen, in a
        // gesture now).
        let gesture_id = egui::Id::new("touchpad_scroll_gesture");
        let (mut phased, mut in_gesture): (bool, bool) =
            ui.ctx().data(|d| d.get_temp(gesture_id)).unwrap_or_default();
        let (scroll, notches, any_notches, zoom_delta, mods, fingers) = ui.input(|i| {
            // Wheel notches this frame (the smoothed delta is spread
            // over several frames, so the zoom steps come from the
            // raw events).
            let mut any_notches = 0.0;
            let notches: f32 = i
                .events
                .iter()
                .map(|e| match e {
                    egui::Event::MouseWheel {
                        unit: u,
                        delta,
                        phase,
                        ..
                    } => {
                        if *phase == egui::TouchPhase::Start {
                            phased = true;
                            in_gesture = true;
                        }
                        let from_touchpad = !phased || in_gesture;
                        if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel) {
                            in_gesture = false;
                        }
                        if pixel_pans
                            && *u == egui::MouseWheelUnit::Point
                            && from_touchpad
                            && !i.modifiers.ctrl
                            && !i.modifiers.command
                        {
                            if *phase == egui::TouchPhase::Move {
                                pixel_pan += *delta;
                            }
                            return 0.0;
                        }
                        if *phase == egui::TouchPhase::Move {
                            let scale = match u {
                                egui::MouseWheelUnit::Point => 1.0,
                                egui::MouseWheelUnit::Line => line,
                                egui::MouseWheelUnit::Page => height,
                            };
                            wheel_points += *delta * scale;
                            if *u != egui::MouseWheelUnit::Point || delta.length() >= 8.0 {
                                wheel_notched = true;
                            }
                            let points = delta.y * scale;
                            let n = points / smooth_wheel_notch(*u, line, height, web);
                            if *u == egui::MouseWheelUnit::Point && delta.length() < 8.0 {
                                zoom_now_notches += n;
                            } else {
                                zoom_glide_notches += n;
                            }
                        }
                        let per = wheel_notch(*u, crate::ui::field::web_wheel());
                        // Either way: a system can send Shift+wheel
                        // sideways.
                        any_notches += (delta.x + delta.y) / per;
                        delta.y / per
                    }
                    egui::Event::Zoom(_) => {
                        pinched = true;
                        0.0
                    }
                    _ => 0.0,
                })
                .sum();
            (
                i.smooth_scroll_delta,
                notches,
                any_notches,
                i.zoom_delta(),
                i.modifiers,
                i.multi_touch().is_some(),
            )
        });
        ui.ctx().data_mut(|d| d.insert_temp(gesture_id, (phased, in_gesture)));
        let hover = response.hover_pos().or_else(|| {
            wheel_through_dialog
                .then(|| ui.ctx().pointer_hover_pos())
                .flatten()
        });
        // A shaping brush: Shift+wheel (Alt+wheel while the wheel
        // scrolls) sizes its nib, and neither zooms nor scrolls.
        let brush_wheel = response.hovered()
            && app.tool.is_shaping_brush()
            && crate::brushes::wheel_resizes(app.settings.wheel_zooms, mods);
        if brush_wheel {
            app.brush_wheel(any_notches);
        }
        if let Some(h) = hover.filter(|_| !brush_wheel) {
            // Options > Tools > Zoom/Pan: the zoom of a notch (#895).
            let step = app.settings.wheel_zoom_factor();
            let zoom_factor = step.powf(notches);
            // Options > Tools > Zoom/Pan > Center mouse when zooming with
            // the mouse wheel: a notch brings the point under the pointer
            // to the middle of the view, and the pointer with it, and the
            // zoom (its whole glide) goes about the middle.
            let wheel_zooms = if app.settings.wheel_zooms {
                !mods.alt && !mods.ctrl && !mods.shift
            } else {
                mods.ctrl
            };
            let anchor = if app.settings.wheel_zoom_centers && zoom_delta == 1.0 && wheel_zooms {
                let center = canvas_rect.center();
                // Where the pointer is, a pointer the last notch sent to
                // the middle and the system has not moved yet included
                // (#5839).
                let at = crate::view_motion::pointer_after_warp(h, &mut app.wheel_warp);
                if notches != 0.0 && at != center {
                    app.view.pan(center - at);
                    if !crate::files::WEB {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::CursorPosition(center));
                        app.wheel_warp = Some((h, center));
                    }
                }
                center
            } else {
                h
            };
            // Ctrl+wheel scrolls sideways (#3087): egui makes a mouse
            // wheel's turn with Ctrl a zoom, spread over a few frames, and
            // the drawing zoomed as with the plain wheel. A touchpad's
            // fine steps with Ctrl (a pinch on some systems) still zoom,
            // and so does every Ctrl+wheel with Ctrl+wheel zooms (#3473).
            let ctrl_pans = app.settings.wheel_zooms
                && !app.settings.ctrl_wheel_zooms
                && mods.ctrl
                && !pinched;
            let pan_id = egui::Id::new("ctrl_wheel_pans");
            if ctrl_pans && wheel_points != egui::Vec2::ZERO {
                ui.ctx().data_mut(|d| d.insert_temp(pan_id, wheel_notched));
            }
            let ctrl_pans = ctrl_pans
                && ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(pan_id))
                    .unwrap_or(false);
            // Ctrl+wheel turned in notches (a mouse wheel): egui makes it
            // a zoom of its own size, spread over a few frames, and one
            // notch at a 1 % step zoomed from 38 % to 214 %. A notch
            // zooms by Zoom per wheel notch, as a plain notch does
            // (#5855); a pinch and a touchpad's fine steps keep egui's
            // even zoom.
            let notch_id = egui::Id::new("ctrl_wheel_notched");
            if (mods.ctrl || mods.command) && wheel_points != egui::Vec2::ZERO {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(notch_id, wheel_notched));
            }
            let ctrl_notches = zoom_delta != 1.0
                && !pinched
                && !fingers
                && ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(notch_id))
                    .unwrap_or(false);
            if pixel_pan != egui::Vec2::ZERO && zoom_delta == 1.0 {
                app.view.pan(pixel_pan);
            } else if ctrl_pans {
                if wheel_points != egui::Vec2::ZERO {
                    app.view.pan(if wheel_points.y != 0.0 {
                        egui::vec2(wheel_points.y, wheel_points.x)
                    } else {
                        wheel_points
                    });
                }
            } else if ctrl_notches {
                if notches != 0.0 {
                    if app.settings.smooth_zoom && !app.settings.light_zoom {
                        let now = ui.input(|i| i.time);
                        app.zoom_glide.set_eased(app.settings.eased_zoom);
                        app.zoom_glide.add(notches, step, anchor, now, &app.view);
                    } else {
                        app.zoom_glide.stop();
                        app.view.zoom_at(anchor, zoom_factor);
                    }
                }
            } else if zoom_delta != 1.0 {
                if pinched || fingers {
                    app.zoom_glide.stop();
                }
                app.view.zoom_at(h, zoom_delta);
            } else if app.settings.wheel_zooms {
                // Alt+wheel scrolls up and down, Shift+wheel sideways (the
                // system may send it sideways already); Alt+wheel scrolled
                // sideways (#3087).
                if mods.alt && scroll != egui::Vec2::ZERO {
                    app.view.pan(scroll);
                } else if mods.shift && scroll != egui::Vec2::ZERO {
                    app.view.pan(if scroll.y != 0.0 {
                        egui::vec2(scroll.y, scroll.x)
                    } else {
                        scroll
                    });
                } else if !mods.shift && (zoom_glide_notches != 0.0 || zoom_now_notches != 0.0) {
                    // A fast wheel zooms more a notch, with the option on
                    // (#1648).
                    if app.settings.zoom_wheel_speed {
                        let now = ui.input(|i| i.time);
                        let all = zoom_glide_notches + zoom_now_notches;
                        let k = app.zoom_glide.boosted_notches(all, now) / all;
                        if k.is_finite() {
                            zoom_glide_notches *= k;
                            zoom_now_notches *= k;
                        }
                    }
                    // A notch zooms in one glide over a few frames instead
                    // of one jump; its frames multiply to the step a
                    // notch (#766), in the browser too (#1016). The glide
                    // is shorter the faster the wheel turns (#1648); with
                    // Smooth zoom off (or Light zoom on) a notch zooms at
                    // once.
                    if zoom_now_notches != 0.0 {
                        app.view.zoom_at(anchor, step.powf(zoom_now_notches));
                    }
                    if zoom_glide_notches != 0.0 {
                        // Light zoom: no glide, one jump a notch.
                        if app.settings.smooth_zoom && !app.settings.light_zoom {
                            let now = ui.input(|i| i.time);
                            app.zoom_glide.set_eased(app.settings.eased_zoom);
                            app.zoom_glide.add(zoom_glide_notches, step, anchor, now, &app.view);
                        } else {
                            app.zoom_glide.stop();
                            app.view.zoom_at(anchor, step.powf(zoom_glide_notches));
                        }
                    }
                }
            } else if mods.ctrl && notches != 0.0 {
                app.view.zoom_at(anchor, zoom_factor);
            } else if scroll != egui::Vec2::ZERO {
                // Shift+wheel sideways; a system (Windows) that sends it
                // sideways already is not turned back up and down (#4114).
                app.view.pan(if mods.shift && scroll.y != 0.0 {
                    egui::vec2(scroll.y, scroll.x)
                } else {
                    scroll
                });
            }
        }
    }
    // The wheel zoom's glide goes on, the pointer on the canvas or not.
    if app.zoom_glide.active() {
        let dt = ui.input(|i| i.stable_dt);
        app.zoom_glide.follow(&app.view);
        let f = app.zoom_glide.advance(dt);
        if f != 1.0 {
            app.view.zoom_at(app.zoom_glide.anchor(), f);
        }
        app.zoom_glide.land(&mut app.view);
        ui.ctx().request_repaint();
    }
    // A flick's slide (Pan inertia, #831).
    app.pan_inertia_tick(ui.ctx());
    let mods = ui.input(|i| i.modifiers);

    // Two fingers on a touch screen pan (and pinch zooms, above):
    // what the first finger began is dropped, so the gesture does
    // not also drag a marquee or an object.
    let two_fingers = ui.input(|i| i.multi_touch());
    // A tap of two fingers undoes, of three redoes (not behind a dialog).
    if matches!(app.dialog, crate::ui::dialogs::Dialog::None) {
        app.touch_taps(ui.ctx(), canvas_rect);
    }
    if let Some(t) = two_fingers {
        if response.rect.contains(t.center_pos) {
            app.pan_drag(t.translation_delta, ui.ctx());
        }
        if !matches!(app.drag, crate::app::Drag::None) {
            app.drag = crate::app::Drag::None;
            app.drag_copy = false;
        }
    }

    // A guideline or the ruler origin dragged out of the rulers
    // follows the pointer until release.
    if app.shows_other_pages()
        && two_fingers.is_none()
        && !app.page_batch.picking
        && app.active_plugin_canvas_tool().is_none()
    {
        let press = ui.input(|i| {
            i.pointer
                .primary_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        // Only a press on the drawing itself: one on a menu, a dialog or
        // a bar lying over another page left that page current, so the
        // menu's Rename or Delete Page went to it (#6534, #6535).
        let on_canvas = |s: &egui::Pos2| {
            canvas_rect.contains(*s)
                && ui
                    .ctx()
                    .layer_id_at(*s)
                    .is_none_or(|l| l == response.layer_id)
        };
        if let Some(s) = press.filter(on_canvas) {
            // Shift+click on the facing page's object adds it to the
            // selection (#3488).
            let adopted = mods.shift
                && app.tool == crate::tools::Tool::Pick
                && app.spread_shift_press(s);
            if !adopted {
                app.multipage_press(s);
            }
        }
    }
    if two_fingers.is_none()
        && !rulers::ruler_drag(app, ui)
        && !app.comments_pointer(&response)
        && !app.perspective_pointer(&response)
        && !app.page_pick_pointer(&response, mods)
    {
        app.canvas_input(&response, mods);
    }
    // A Shift+drag sizing the brush ends with the button, wherever it is
    // let go, and with the tool.
    if app.brush_resize.is_some()
        && (!app.tool.is_shaping_brush() || !ui.input(|i| i.pointer.primary_down()))
    {
        app.brush_resize = None;
    }
    app.perspective_tick();

    canvas::draw_canvas(app, &painter, canvas_rect);
    crate::plugins::draw_canvas_tool(app, &painter, &response);
    canvas::draw_guides(app, &painter, canvas_rect);
    rulers::draw_origin_drag(app, &painter, canvas_rect);
    canvas::draw_effect_nodes(app, &painter);
    envelope_ui::draw_envelopes(app, &painter);
    dimension_bar::draw_preview(app, &painter);
    callout_bar::draw_preview(app, &painter);
    crate::balloons::draw_handles(app, &painter);
    distort_bar::draw_handles(app, &painter);
    extrude_bar::draw_handles(app, &painter);
    crop_bar::draw_area(app, &painter, canvas_rect);
    crop_bar::canvas_buttons(app, ui, canvas_rect);
    opentype_popup::canvas_button(app, ui, canvas_rect);
    canvas::draw_docker_preview(app, &painter);
    crate::step_repeat::draw_preview(app, &painter);
    canvas::draw_live_guides(app, &painter, canvas_rect);
    canvas::draw_snap_mark(app, &painter);
    crate::brushes::draw_resize(app, &painter);
    let text_drop_target = app.right_drag_text_target(mods);
    app.draw_right_drag(&painter, mods, text_drop_target);
    crate::touch_modifiers::keys_on_drawing(app, ui, canvas_rect);
    crate::touch_bars::bars_on_drawing(app, ui, canvas_rect);
    context::context_menu(app, ui, &response);
    crate::drop_menu::drop_menu_ui(app, ui);
    crate::fill_tool::node_bar(app, ui);
    app.end_stale_arrow_preview(ui.ctx().cumulative_pass_nr());
    crate::color_points::point_bar(app, ui);
    let listen = response.hovered()
        && matches!(app.dialog, crate::ui::dialogs::Dialog::None)
        && !app.editing_text()
        && !ui.ctx().egui_wants_keyboard_input();
    crate::canvas_fx::tick(ui, canvas_rect, listen);

    // Scrollbars, document navigator, page tabs, Navigator button.
    window_bars::window_bars(app, ui, full, canvas_rect, ruler);
    help_strip::draw(app, ui, canvas_rect);

    if app.show_rulers {
        rulers::rulers(app, ui, full);
    }

    // A right click during a move ends the windowing layer's drag (the
    // move goes on while the left button is held): the pointer keeps
    // being drawn until the move ends.
    if response.hovered() || response.dragged() || app.transforming() {
        let (shift, ctrl, alt, primary, middle, pos) = ui.input(|i| {
            (
                i.modifiers.shift,
                i.modifiers.ctrl,
                i.modifiers.alt,
                i.pointer.primary_down(),
                i.pointer.middle_down(),
                i.pointer.hover_pos().or(i.pointer.latest_pos()),
            )
        });
        let cursor = if text_drop_target.is_some() {
            cursors::ToolCursor::System(egui::CursorIcon::PointingHand)
        } else {
            let c = cursors::for_tool_with_ctrl(app, shift, ctrl, primary, middle, pos);
            cursors::with_builder_minus(app, c, alt)
        };
        if app.settings.crosshair_to_edges
            && app.settings.crosshair_with_lines
            && cursors::has_cross_hair(cursor)
        {
            // Drawn with its lines in the same frame, so the two never
            // part (#2996).
            cursors::show_painted(ui.ctx(), cursor, pos);
        } else {
            cursors::show(ui.ctx(), cursor, pos);
        }
        if app.settings.crosshair_to_edges {
            if let Some(p) = pos.filter(|p| canvas_rect.contains(*p)) {
                cursors::paint_edge_lines(&painter, cursor, p, canvas_rect);
            }
        }
        // A colour eyedropper waiting to sample: the colour under the
        // pointer beside it (#990).
        let picker = crate::ui::color_picker::picking(ui.ctx());
        if let (true, Some(at), Some(p)) = (
            (picker || app.color_readout_wanted(ctrl)) && !primary && !middle,
            pos,
            app.pointer_page,
        ) {
            if let Some(r) = app.hover_reading(p, shift, picker) {
                cursors::paint_color_readout(ui.ctx(), at, r);
            }
        }
        // Variable Outline: an inner side reaching past the centre of a
        // bend comes to a point; the tool says it is the shape, not a fault.
        if let (crate::tools::Tool::VariableOutline, Some(at)) = (app.tool, pos) {
            if app.variable_outline_folds() {
                cursors::paint_pointer_note(
                    ui.ctx(),
                    at,
                    &crate::i18n::tr("status_hint.variable_outline_fold"),
                );
            }
        }
        // A scale, turn or slant that leaves the original (after a right
        // click): the plus a move's pointer carries, beside the pointer.
        if app.drag_copy && app.transforming() && !matches!(app.drag, crate::app::Drag::Move { .. })
        {
            if let Some(p) = pos {
                cursors::paint_copy_plus(ui.ctx(), p);
            }
        }
    }
}

/// The Navigator: the small button in the corner between the scrollbars
/// opens a thumbnail of the page while the button is held; moving the
/// pointer over the thumbnail pans the view to that spot.
pub(crate) fn view_navigator(app: &mut App, ui: &mut Ui, corner: egui::Rect, canvas: egui::Rect) {
    let resp = ui.interact(
        corner,
        egui::Id::new("view_navigator"),
        Sense::click_and_drag(),
    );
    let painter = ui.painter_at(corner);
    if resp.hovered() {
        painter.rect_filled(corner, 0.0, Tokens::tool_hover());
    }
    // A magnifier over a cross.
    let c = corner.center() + egui::vec2(-1.0, -1.0);
    let s = egui::Stroke::new(1.2, Tokens::text_dim());
    painter.circle_stroke(c, 4.5, s);
    painter.line_segment([c + egui::vec2(3.3, 3.3), c + egui::vec2(6.5, 6.5)], s);
    painter.line_segment([c + egui::vec2(-2.5, 0.0), c + egui::vec2(2.5, 0.0)], s);
    painter.line_segment([c + egui::vec2(0.0, -2.5), c + egui::vec2(0.0, 2.5)], s);
    let resp = resp.rich_tip(crate::i18n::tr("status.navigator"));
    // Its key (View > Navigator, N unless changed in Options) held over
    // the drawing opens the Navigator as the held button does (live test
    // of 0.41), while no field or text takes the keys.
    let free = app.text_edit.is_none()
        && !ui.ctx().egui_wants_keyboard_input()
        && matches!(app.dialog, crate::ui::dialogs::Dialog::None);
    let key_held = free && navigator_key_held(app, ui);
    if !app.has_document() {
        app.navigator_pinned = false;
    }
    // Opened from the menu it stays until Esc or a click: a click on the
    // picture goes there, anywhere else closes it (see the pop-up below).
    let pinned = app.navigator_pinned;
    if pinned && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        app.navigator_pinned = false;
    }
    let down = ui.input(|i| i.pointer.primary_down()) || key_held || app.navigator_pinned;
    if resp.drag_started() || resp.is_pointer_button_down_on() || key_held || app.navigator_pinned {
        app.navigator_open = true;
    }
    if !down {
        app.navigator_open = false;
        app.navigator_tex = None;
        return;
    }
    if !app.navigator_open {
        return;
    }
    // Thumbnail of the whole drawing, the page and whatever lies around
    // it on the desktop (#2053), rendered once per opening. In the
    // Multipage View every page shown, where it sits: it showed the
    // current page only, so no other page could be reached (#6158).
    let page_rect = app.page_rect();
    let shown = if app.shows_other_pages() {
        app.shown_pages()
    } else {
        Vec::new()
    };
    let page = app
        .doc()
        .content_bounds(app.page)
        .ok()
        .flatten()
        .map_or(page_rect, |b| b.union(page_rect));
    let page = shown.iter().fold(page, |a, (_, r)| a.union(*r));
    // Fit it in a 220 px square without changing its aspect.
    let max_side = 220.0_f32;
    let ratio = (page.height() / page.width().max(1e-6)) as f32;
    let (thumb_w, thumb_h) = if ratio > 1.0 {
        ((max_side / ratio).max(40.0), max_side)
    } else {
        (max_side, (max_side * ratio).max(40.0))
    };
    if app.navigator_tex.is_none() {
        let dpi = thumb_w as f64 / page.width() * 25.4;
        let picture = if shown.is_empty() {
            tracedraw_render::render_area_image(app.doc(), app.page, page, dpi)
        } else {
            navigator_pages(app, &shown, page, dpi)
        };
        if let Some(pm) = picture {
            let (w, h) = (pm.width() as usize, pm.height() as usize);
            let mut rgba = Vec::with_capacity(w * h * 4);
            for px in pm.pixels() {
                let c = px.demultiply();
                rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            app.navigator_tex = Some(ui.ctx().load_texture(
                "navigator",
                img,
                egui::TextureOptions::LINEAR,
            ));
        }
    }
    let mut area_rect = egui::Rect::from_min_max(
        egui::pos2(corner.max.x - thumb_w - 8.0, corner.min.y - thumb_h - 8.0),
        egui::pos2(corner.max.x, corner.min.y),
    );
    // Opened with its key, it comes up at the pointer,
    // with the spot of the view's centre under the pointer so the view
    // does not jump: it always came up in the corner (#3086). The place
    // is kept while it is open, so moving over it pans.
    let at_id = egui::Id::new("navigator_at_pointer");
    if key_held {
        let kept = ui.ctx().data(|d| d.get_temp::<egui::Pos2>(at_id));
        let at = kept.or_else(|| {
            let pointer = ui
                .input(|i| i.pointer.latest_pos())
                .filter(|p| canvas.contains(*p))?;
            let vis = app.view.visible_page_rect(canvas);
            let cx = (((vis.x0 + vis.x1) / 2.0 - page.x0) / page.width()) as f32 * thumb_w;
            let cy = ((page.y1 - (vis.y0 + vis.y1) / 2.0) / page.height()) as f32 * thumb_h;
            let m = egui::Frame::popup(ui.style()).total_margin();
            let min = pointer - egui::vec2(cx + m.left, cy + m.top);
            let size = egui::vec2(thumb_w + m.sum().x, thumb_h + m.sum().y);
            let max = (canvas.max - size).max(canvas.min);
            let min = min.clamp(canvas.min, max);
            ui.ctx().data_mut(|d| d.insert_temp(at_id, min));
            Some(min)
        });
        if let Some(min) = at {
            area_rect = egui::Rect::from_min_size(min, area_rect.size());
        }
    } else {
        ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(at_id));
    }
    // Shown only because View > Navigator opened it (no button or key
    // held): the picture follows clicks, not the pointer passing over.
    let pinned_only =
        app.navigator_pinned && !key_held && !resp.is_pointer_button_down_on() && !resp.dragged();
    let mut close_pin = false;
    egui::Area::new(egui::Id::new("view_navigator_popup"))
        .fixed_pos(area_rect.min)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(thumb_w, thumb_h), Sense::hover());
                let pt = ui.painter();
                let ground = if shown.is_empty() {
                    egui::Color32::WHITE
                } else {
                    Tokens::panel()
                };
                pt.rect_filled(rect, 0.0, ground);
                if let Some(tex) = &app.navigator_tex {
                    pt.image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                let sx = rect.width() / page.width() as f32;
                let sy = rect.height() / page.height() as f32;
                let to_thumb = |x: f64, y: f64| {
                    egui::pos2(
                        rect.min.x + (x - page.x0) as f32 * sx,
                        rect.max.y - (y - page.y0) as f32 * sy,
                    )
                };
                // The page's edge, so the desktop around it can be told;
                // every page's in the Multipage View.
                let edges = std::iter::once(page_rect).chain(shown.iter().map(|(_, r)| *r));
                for r in edges {
                    let pr = egui::Rect::from_two_pos(to_thumb(r.x0, r.y1), to_thumb(r.x1, r.y0));
                    pt.rect_stroke(
                        pr,
                        0.0,
                        egui::Stroke::new(1.0, Tokens::text_dim()),
                        egui::StrokeKind::Inside,
                    );
                }
                // Visible area as a rectangle on the thumbnail.
                let vis = app.view.visible_page_rect(canvas);
                let vr =
                    egui::Rect::from_two_pos(to_thumb(vis.x0, vis.y1), to_thumb(vis.x1, vis.y0))
                        .intersect(rect);
                pt.rect_stroke(
                    vr,
                    0.0,
                    egui::Stroke::new(1.5, Tokens::SELECTION),
                    egui::StrokeKind::Inside,
                );
                // Opened from the menu: a press on the picture goes there
                // (and follows the pointer while held), its release or a
                // press anywhere else closes it.
                let (origin, pressed, held, released) = ui.input(|i| {
                    (
                        i.pointer.press_origin(),
                        i.pointer.primary_pressed(),
                        i.pointer.primary_down(),
                        i.pointer.primary_released(),
                    )
                });
                // Where the press began is gone on its release's frame:
                // kept here meanwhile.
                let kept = egui::Id::new("navigator_press_on_picture");
                if pressed {
                    let on = origin.is_some_and(|o| rect.contains(o));
                    ui.ctx().data_mut(|d| d.insert_temp(kept, on));
                }
                let on_picture =
                    ui.ctx().data(|d| d.get_temp::<bool>(kept)) == Some(true) && (held || released);
                if released {
                    ui.ctx().data_mut(|d| d.remove::<bool>(kept));
                }
                if pinned_only && ((pressed && !on_picture) || (released && on_picture)) {
                    close_pin = true;
                }
                let pans = !pinned_only || (held && on_picture);
                // Pointer over the thumbnail: centre the view there.
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()).filter(|_| pans) {
                    if rect.contains(pos) {
                        let px = page.x0 + ((pos.x - rect.min.x) / sx) as f64;
                        let py = page.y0 + ((rect.max.y - pos.y) / sy) as f64;
                        let target = app.view.to_screen(Point::new(px, py));
                        let delta = canvas.center() - target;
                        if delta.length() > 0.01 {
                            app.view.pan(delta);
                            // The canvas was painted before this pan; redraw.
                            ui.ctx().request_repaint();
                        }
                    }
                }
            });
        });
    if close_pin {
        app.navigator_pinned = false;
        ui.ctx().request_repaint();
    }
}

/// The Navigator's picture in the Multipage View: each page shown drawn
/// where it sits in `area` (the current page's coordinates), at `dpi`,
/// on nothing between the pages (#6158).
fn navigator_pages(
    app: &App,
    shown: &[(tracedraw_core::PageId, tracedraw_core::geometry::Rect)],
    area: tracedraw_core::geometry::Rect,
    dpi: f64,
) -> Option<tiny_skia::Pixmap> {
    let zoom = dpi / 25.4;
    let w = (area.width() * zoom).round().clamp(1.0, 4096.0) as u32;
    let h = (area.height() * zoom).round().clamp(1.0, 4096.0) as u32;
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    let doc = app.doc();
    for (id, r) in shown {
        // The page's own coordinates: its paper from 0, 0.
        let own = tracedraw_core::geometry::Rect::new(0.0, 0.0, r.width(), r.height());
        let Some(one) = tracedraw_render::render_area_image(doc, *id, own, dpi) else {
            continue;
        };
        let x = ((r.x0 - area.x0) * zoom).round() as i32;
        let y = ((area.y1 - r.y1) * zoom).round() as i32;
        pm.draw_pixmap(
            x,
            y,
            one.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }
    Some(pm)
}

/// View > Navigator's command: its key held shows the Navigator.
pub(crate) const NAVIGATOR_KEY: &str = "menu.view.navigator";
/// Its built-in key: free in the shortcut table
/// (`options::tests::no_two_default_commands_share_a_shortcut`).
pub(crate) const NAVIGATOR_DEFAULT_KEYS: &str = "N";

/// Whether a key of View > Navigator (the user's, else N) is held with
/// exactly its modifiers.
fn navigator_key_held(app: &App, ui: &Ui) -> bool {
    let keys = crate::shortcuts::keys_for(
        &app.settings.shortcuts,
        NAVIGATOR_KEY,
        Some(NAVIGATOR_DEFAULT_KEYS),
    );
    ui.input(|i| {
        keys.iter()
            .filter_map(|k| crate::shortcuts::parse(k))
            .any(|(m, k)| i.key_down(k) && i.modifiers.matches_exact(m))
    })
}

#[cfg(test)]
mod tests {
    /// The window's title bar follows the theme chosen in TraceDraw, not
    /// the system's: switching to Dark asks the window for a dark frame,
    /// back to Light for a light one, at once (#1920).
    #[test]
    fn the_window_frame_follows_the_theme() {
        let ctx = crate::theme::ui_context();
        let theme_asked = |id: &str| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                super::apply_theme(ui.ctx(), id);
            });
            out.textures_delta.clear();
            out.viewport_output
                .get(&egui::ViewportId::ROOT)
                .into_iter()
                .flat_map(|v| v.commands.iter())
                .rev()
                .find_map(|c| match c {
                    egui::ViewportCommand::SetTheme(t) => Some(*t),
                    _ => None,
                })
        };
        assert_eq!(theme_asked("dark"), Some(egui::SystemTheme::Dark));
        assert_eq!(theme_asked("medium_dark"), Some(egui::SystemTheme::Dark));
        assert_eq!(theme_asked("light"), Some(egui::SystemTheme::Light));
        crate::theme::set_theme(crate::theme::Theme::Light);
    }

    /// One browser wheel notch (100 pixels, or three lines at egui's
    /// web line speed of 8 points) zooms 15 %, as a desktop notch
    /// does; it zoomed about 5.7 times or 52 % at once (#1016).
    #[test]
    fn a_browser_wheel_notch_zooms_as_a_desktop_notch() {
        use egui::MouseWheelUnit::{Line, Page, Point};
        let zoom = |smoothed: f32, unit, line, web| {
            1.15f32.powf(smoothed / super::smooth_wheel_notch(unit, line, 800.0, web))
        };
        // The browser: Chrome, Edge and Safari send 100 pixels a notch,
        // Firefox three lines.
        assert!((zoom(100.0, Point, 8.0, true) - 1.15).abs() < 1e-4);
        assert!((zoom(3.0 * 8.0, Line, 8.0, true) - 1.15).abs() < 1e-4);
        assert!((zoom(-100.0, Point, 8.0, true) - 1.0 / 1.15).abs() < 1e-4);
        assert!((zoom(0.1 * 800.0, Page, 8.0, true) - 1.15).abs() < 1e-4);
        // The desktop keeps one line of 40 points a notch.
        assert!((zoom(40.0, Line, 40.0, false) - 1.15).abs() < 1e-4);
        assert!((zoom(40.0, Point, 40.0, false) - 1.15).abs() < 1e-4);
        // The raw notches of the scroll setting's Ctrl+wheel: one each.
        for (unit, raw) in [(Line, 3.0), (Point, 100.0)] {
            assert_eq!(raw / super::wheel_notch(unit, true), 1.0);
        }
        assert_eq!(1.0 / super::wheel_notch(Line, false), 1.0);
        assert_eq!(50.0 / super::wheel_notch(Point, false), 1.0);
        // A zero line speed never divides by zero.
        assert!(super::smooth_wheel_notch(Line, 0.0, 800.0, false) >= 1.0);
    }

    /// D#5140: the sharp interface gives whole screen pixels per point:
    /// at 125 % one pixel (a little smaller than the system's size), at
    /// 150 % one too (halves go to the smaller size), at 175 % two, and
    /// a monitor at 100 % or 200 % keeps the chosen size.
    #[test]
    fn the_sharp_interface_falls_on_whole_pixels() {
        let px = |zoom: f32, native: f32| sharp_zoom(zoom, native) * native;
        for (zoom, native, pixels) in [
            (1.0, 1.25, 1.0),
            (1.0, 1.5, 1.0),
            (1.0, 1.75, 2.0),
            (1.0, 1.0, 1.0),
            (1.0, 2.0, 2.0),
            (1.25, 2.0, 2.0),
            (1.5, 1.25, 2.0),
            (0.5, 1.0, 1.0),
        ] {
            assert!(
                (px(zoom, native) - pixels).abs() < 1e-4,
                "{zoom} at {native}"
            );
        }
        assert_eq!(sharp_zoom(1.0, 0.0), 1.0);
        // Off, the interface keeps the chosen size and smooth glyph places.
        let ctx = egui::Context::default();
        apply_ui_scale(&ctx, 1.25, false);
        assert!((ui_zoom(1.25) - 1.25).abs() < 1e-6);
        assert!(ctx.global_style().visuals.text_options.subpixel_binning);
        apply_ui_scale(&ctx, 1.0, true);
        assert!(!ctx.global_style().visuals.text_options.subpixel_binning);
        apply_ui_scale(&ctx, 1.0, false);
    }

    #[test]
    fn interface_size_is_relative_to_the_system_scaling() {
        // No choice made, or 100 %: the system's size, whatever the
        // monitor's scaling.
        assert_eq!(interface_size(0.0), 1.0);
        assert_eq!(interface_size(1.0), 1.0);
        assert!(UI_SIZES
            .iter()
            .all(|s| (interface_size(*s) - s).abs() < 1e-6));
        // 100 %: one interface point per pixel at the system's scaling,
        // on every system.
        let base = 1.0;
        assert_eq!(BASE_ZOOM, base);
        assert!((ui_zoom(0.0) - base).abs() < 1e-6);
        assert!((ui_zoom(1.0) - base).abs() < 1e-6);
        // 125 % is a quarter larger than 100 %.
        assert!((ui_zoom(1.25) - 1.25 * base).abs() < 1e-6);
        assert!((ui_zoom(2.0) - 2.0 * ui_zoom(1.0)).abs() < 1e-6);
        // Nonsense falls back to the system's size.
        for bad in [9.0, 0.1, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(interface_size(bad), 1.0, "{bad}");
            assert_eq!(ui_zoom(bad), BASE_ZOOM, "{bad}");
        }
    }

    /// The Touch workspace draws the interface larger and keeps drawings
    /// at their real size at zoom 100 %; the other workspaces leave the
    /// size as chosen.
    #[test]
    fn the_touch_workspace_is_larger_and_keeps_real_sizes() {
        let mut app = App::headless();
        app.settings.ui_size = 1.0;
        let ppi = crate::settings::screen_points_per_inch(&app.settings);
        app.set_workspace(crate::app::Workspace::Touch);
        assert_eq!(app.settings.workspace, "touch");
        let s = crate::settings::effective_ui_size(&app.settings);
        assert!((s - crate::settings::TOUCH_SCALE).abs() < 1e-6);
        // Bigger points, so fewer of them per inch: the same inch on screen.
        let touch_ppi = crate::settings::screen_points_per_inch(&app.settings);
        assert!((touch_ppi * crate::settings::TOUCH_SCALE - ppi).abs() < 1e-3);
        assert!(!app.show_rulers && !app.show_dockers && !app.show_status_bar);
        assert!(app.show_toolbox && app.show_property_bar);
        // At most 400 %.
        app.settings.ui_size = 3.5;
        assert!((crate::settings::effective_ui_size(&app.settings) - 4.0).abs() < 1e-6);
        app.set_workspace(crate::app::Workspace::Default);
        assert!((crate::settings::effective_ui_size(&app.settings) - 3.5).abs() < 1e-6);
        assert!(crate::app::Workspace::ALL
            .iter()
            .all(|w| crate::app::Workspace::from_id(w.id()) == *w));
    }

    use super::*;
    use crate::app::DockerTab;
    use crate::tools::Tool;
    use tracedraw_core::geometry::{Point, Rect};
    use tracedraw_core::ShapeKind;

    fn mixed_app() -> App {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 2.0,
                corners: None,
            })
            .expect("rect");
        app.new_shape(ShapeKind::Ellipse {
            rect: Rect::new(70.0, 10.0, 120.0, 40.0),
            arc: None,
        });
        app.start_text(Point::new(20.0, 80.0), None);
        app.text_insert("Docker test");
        app.finish_text();
        app.select(vec![r]);
        app.duplicate();
        app.convert_to_bitmap(50.0, true);
        app.create_table(Rect::new(10.0, 120.0, 80.0, 160.0));
        app.select_all();
        app
    }

    fn frame(ctx: &egui::Context, app: &mut App) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| root(app, ui));
        out.textures_delta.clear();
    }

    fn frame_with(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| root(app, ui));
        out.textures_delta.clear();
    }

    fn button(pos: egui::Pos2, pressed: bool, button: egui::PointerButton) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A primary-button drag in screen space, one frame per step.
    fn drag(ctx: &egui::Context, app: &mut App, from: egui::Pos2, to: egui::Pos2) {
        frame_with(ctx, app, vec![egui::Event::PointerMoved(from)]);
        frame_with(
            ctx,
            app,
            vec![button(from, true, egui::PointerButton::Primary)],
        );
        for i in 1..=3 {
            let t = i as f32 / 3.0;
            let p = from + (to - from) * t;
            frame_with(ctx, app, vec![egui::Event::PointerMoved(p)]);
        }
        frame_with(
            ctx,
            app,
            vec![button(to, false, egui::PointerButton::Primary)],
        );
        frame_with(ctx, app, Vec::new());
    }

    fn click(ctx: &egui::Context, app: &mut App, at: egui::Pos2, b: egui::PointerButton) {
        frame_with(ctx, app, vec![egui::Event::PointerMoved(at)]);
        frame_with(ctx, app, vec![button(at, true, b)]);
        frame_with(ctx, app, vec![button(at, false, b)]);
        frame_with(ctx, app, Vec::new());
    }

    /// Every tip the bars give, for every tool with nothing, each object
    /// and everything selected, written to `$TIPS_OUT` (one per line).
    #[test]
    #[ignore]
    fn collect_bar_tips() {
        let Some(out) = std::env::var_os("TIPS_OUT") else {
            return;
        };
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        frame(&ctx, &mut app);
        app.select_all();
        let ids = app.selection.clone();
        crate::ui::tips::start_recording();
        for tool in Tool::ALL {
            app.set_tool(tool);
            let mut sels = vec![Vec::new(), ids.clone()];
            sels.extend(ids.iter().map(|i| vec![*i]));
            for sel in sels {
                app.select(sel);
                frame(&ctx, &mut app);
                frame(&ctx, &mut app);
            }
        }
        let tips = crate::ui::tips::recorded();
        let text: Vec<String> = tips.iter().map(|t| t.replace('\n', "\\n")).collect();
        std::fs::write(out, text.join("\n")).unwrap();
    }

    /// Every tool gets a drag across the page, a drag starting on an
    /// object, a click on an object, a click on empty space and a right
    /// click, in the real window with pointer events; nothing panics and
    /// the document keeps its page.
    #[test]
    fn every_tool_survives_pointer_input() {
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        frame(&ctx, &mut app);
        app.zoom_to_page();
        frame(&ctx, &mut app);
        // Where the first rectangle (10..60 x 10..40 mm) is on screen.
        let on_rect = app
            .view
            .to_screen(tracedraw_core::geometry::Point::new(35.0, 25.0));
        let empty = app
            .view
            .to_screen(tracedraw_core::geometry::Point::new(150.0, 250.0));
        let far = app
            .view
            .to_screen(tracedraw_core::geometry::Point::new(190.0, 200.0));
        for tool in Tool::ALL {
            app.set_tool(tool);
            app.select_all();
            drag(&ctx, &mut app, empty, far);
            drag(&ctx, &mut app, on_rect, far);
            click(&ctx, &mut app, on_rect, egui::PointerButton::Primary);
            click(&ctx, &mut app, empty, egui::PointerButton::Primary);
            click(&ctx, &mut app, on_rect, egui::PointerButton::Secondary);
            frame_with(
                &ctx,
                &mut app,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            app.dialog = crate::ui::dialogs::Dialog::None;
            app.finish_text();
            assert!(!app.doc().pages.is_empty(), "{tool:?}");
        }
        // Undo everything that was drawn.
        for _ in 0..200 {
            if app.engine.undo_label().is_none() {
                break;
            }
            app.undo();
        }
        frame(&ctx, &mut app);
    }

    /// #3211: the toolbox takes commands dragged onto it, after its
    /// tools; one without a picture (Page Border) shows the start of its
    /// name and runs with a click, and dragged off it goes.
    #[test]
    fn the_toolbox_takes_commands_after_its_tools() {
        use crate::ui::bar_items::{apply_drop, drop_target, items, ItemBar, ItemDrag};
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let drawn = |app: &App| {
            app.shown_bar_slots
                .iter()
                .find(|s| s.bar == ItemBar::Toolbox)
                .cloned()
                .expect("the toolbox takes drops")
        };
        let toolbox = drawn(&app);
        assert!(toolbox.items.is_empty(), "no commands at first");
        assert!(toolbox.vertical, "a column on the left");
        // A drop anywhere on the toolbox goes after its tools.
        assert_eq!(
            drop_target(&app.shown_bar_slots, toolbox.rect.center()).map(|t| (t.0, t.1)),
            Some((ItemBar::Toolbox, 0))
        );
        let key = "menu.view.page_border";
        let page_border = ItemDrag {
            item: key.into(),
            from: None,
        };
        apply_drop(&mut app, &page_border, Some((ItemBar::Toolbox, 0)));
        assert_eq!(items(&app, ItemBar::Toolbox), vec![key.to_string()]);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let r = drawn(&app).items[0];
        assert!(
            r.top() > toolbox.rect.top() + 100.0,
            "after the tools: {r:?}"
        );
        let shown = app.show_page_border;
        frame_with(&ctx, &mut app, vec![egui::Event::PointerMoved(r.center())]);
        frame_with(
            &ctx,
            &mut app,
            vec![button(r.center(), true, egui::PointerButton::Primary)],
        );
        frame_with(
            &ctx,
            &mut app,
            vec![button(r.center(), false, egui::PointerButton::Primary)],
        );
        frame(&ctx, &mut app);
        assert_ne!(app.show_page_border, shown, "the button runs Page Border");
        // Off the toolbox it goes; Reset leaves it with its tools only.
        apply_drop(
            &mut app,
            &ItemDrag {
                item: key.into(),
                from: Some((ItemBar::Toolbox, 0)),
            },
            None,
        );
        assert!(items(&app, ItemBar::Toolbox).is_empty());
        apply_drop(&mut app, &page_border, Some((ItemBar::Toolbox, 0)));
        crate::ui::bars::reset(&mut app);
        assert!(items(&app, ItemBar::Toolbox).is_empty());
    }

    /// #3264: a toolbar the user makes in Options > Customization >
    /// Command Bars is drawn in a row of its own, empty at first; a menu
    /// command without a picture dragged onto it from the Commands page
    /// sits on it named in words and runs with a click; the Command Bars
    /// page's New and Delete make and take it away.
    #[test]
    fn a_toolbar_the_user_makes_holds_commands_without_pictures() {
        use crate::ui::bar_items::{apply_drop, items, ItemBar, ItemDrag};
        use crate::ui::bars::Bar;
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        frame(&ctx, &mut app);
        let Some(Bar::Custom(slot)) = app.settings.bars.add_custom("Mine") else {
            panic!("a toolbar made");
        };
        let bar = ItemBar::Custom(slot);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let drawn = |app: &App| {
            app.shown_bar_slots
                .iter()
                .find(|s| s.bar == bar)
                .cloned()
                .expect("the new toolbar is drawn")
        };
        assert!(drawn(&app).items.is_empty(), "made empty");
        assert!(drawn(&app).rect.width() >= 40.0, "with room to drop on");
        // Page Border has no picture of its own (#3211).
        let key = "menu.view.page_border";
        assert!(!crate::ui::menus::has_menu_picture(key));
        apply_drop(
            &mut app,
            &ItemDrag {
                item: key.into(),
                from: None,
            },
            Some((bar, 0)),
        );
        assert_eq!(items(&app, bar), vec![key.to_string()]);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let r = drawn(&app).items[0];
        assert!(
            r.width() > 40.0,
            "named in words, wider than a picture button: {r:?}"
        );
        let shown = app.show_page_border;
        frame_with(&ctx, &mut app, vec![egui::Event::PointerMoved(r.center())]);
        frame_with(
            &ctx,
            &mut app,
            vec![button(r.center(), true, egui::PointerButton::Primary)],
        );
        frame_with(
            &ctx,
            &mut app,
            vec![button(r.center(), false, egui::PointerButton::Primary)],
        );
        frame(&ctx, &mut app);
        assert_ne!(app.show_page_border, shown, "the button runs Page Border");
        // Hidden from Window > Toolbars, it is not drawn.
        Bar::Custom(slot).set_visible(&mut app, false);
        frame(&ctx, &mut app);
        assert!(app.shown_bar_slots.iter().all(|s| s.bar != bar));
        // Deleted, it goes with its buttons.
        crate::ui::options::delete_custom_bar(&mut app, slot);
        assert!(app.settings.bars.custom.is_empty());
        assert!(!app.settings.bar_items.contains_key(Bar::Custom(slot).id()));
        frame(&ctx, &mut app);
    }

    /// The Touch workspace with a finger only (#1611): the Standard
    /// toolbar's Delete deletes the selection, its Panels button shows
    /// the dockers the workspace starts without, and a finger held on an
    /// object opens the object's menu (egui's long press, the right
    /// click of a touch screen), whose Delete works too.
    #[test]
    fn a_finger_deletes_opens_the_panels_and_the_object_menu() {
        use crate::ui::bar_items::{items, ItemBar};
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        app.set_workspace(crate::app::Workspace::Touch);
        let clock = std::cell::Cell::new(0.0);
        let timed = |app: &mut App, events: Vec<egui::Event>, dt: f64| {
            clock.set(clock.get() + dt);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| root(app, ui));
            out.textures_delta.clear();
        };
        // A finger down at `at` for `secs`, then lifted.
        let finger = |app: &mut App, at: egui::Pos2, secs: f64| {
            let touch = |phase| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(3),
                phase,
                pos: at,
                force: None,
            };
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::Start),
                    egui::Event::PointerMoved(at),
                    button(at, true, egui::PointerButton::Primary),
                ],
                0.05,
            );
            let mut held = 0.0;
            while held + 0.05 < secs {
                timed(app, Vec::new(), 0.05);
                held += 0.05;
            }
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::End),
                    button(at, false, egui::PointerButton::Primary),
                    egui::Event::PointerGone,
                ],
                0.05,
            );
            timed(app, Vec::new(), 0.05);
        };
        for _ in 0..5 {
            timed(&mut app, Vec::new(), 0.05);
        }
        app.zoom_to_page();
        timed(&mut app, Vec::new(), 0.05);
        let button_at = |app: &App, id: &str| {
            let i = items(app, ItemBar::Standard)
                .iter()
                .position(|b| b == id)
                .expect("on the bar");
            let slot = app
                .shown_bar_slots
                .iter()
                .find(|s| s.bar == ItemBar::Standard)
                .expect("the Standard toolbar is drawn");
            let r = slot.items[i];
            assert!(
                r.right() <= 1600.0 && r.bottom() <= 1000.0,
                "{id} is on the screen: {r:?}"
            );
            r.center()
        };
        // Delete.
        let before = shape_count(&app);
        assert!(!app.selection.is_empty());
        let at = button_at(&app, "delete");
        finger(&mut app, at, 0.1);
        assert!(app.selection.is_empty());
        assert!(shape_count(&app) < before, "the toolbar's Delete deleted");
        app.undo();
        assert_eq!(shape_count(&app), before);
        // The panels.
        assert!(!app.show_dockers);
        let at = button_at(&app, "dockers");
        finger(&mut app, at, 0.1);
        assert!(app.show_dockers, "the Panels button shows the dockers");
        finger(&mut app, at, 0.1);
        assert!(!app.show_dockers);
        // A finger held on an object: its menu, with it selected.
        app.select(Vec::new());
        timed(&mut app, Vec::new(), 0.05);
        let on_rect = app.view.to_screen(Point::new(35.0, 25.0));
        let before = shape_count(&app);
        finger(&mut app, on_rect, 1.2);
        assert!(app.context_menu.is_some(), "a long press opens the menu");
        assert_eq!(app.selection.len(), 1, "of the object under the finger");
        assert_eq!(shape_count(&app), before, "the hold moved or drew nothing");
        // The bare page: the page's menu.
        app.context_menu = None;
        timed(&mut app, Vec::new(), 0.05);
        let empty = app.view.to_screen(Point::new(150.0, 250.0));
        app.select(Vec::new());
        finger(&mut app, empty, 1.2);
        assert!(app.context_menu.is_some(), "a long press on the page");
        assert_eq!(shape_count(&app), before);
    }

    /// The touch bars (#1691): a finger's tap on an object brings the
    /// column beside it, whose Duplicate copies; with two objects the bar
    /// over the drawing aligns them; a second finger touching the
    /// drawing while a finger moves an object leaves the original and
    /// moves a copy.
    #[test]
    fn touch_bars_beside_the_selection_and_a_second_finger_copies() {
        use crate::touch_bars::BarCommand;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        app.settings.autocorrect.enabled = false;
        app.show_welcome = false;
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(100.0, 60.0, 150.0, 90.0),
            radius: 0.0,
            corners: None,
        })
        .expect("shape");
        app.select(Vec::new());
        let clock = std::cell::Cell::new(0.0);
        let timed = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.05);
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            crate::touch_modifiers::fingers_on_keys(app, &mut input);
            crate::touch_bars::second_finger_copies(app, &mut input);
            app.touch_mods.apply(&ctx, &mut input);
            let mut out = ctx.run_ui(input, |ui| root(app, ui));
            out.textures_delta.clear();
        };
        let finger = |id: u64, phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        };
        let tap = |app: &mut App, at: egui::Pos2| {
            timed(
                app,
                vec![
                    finger(3, egui::TouchPhase::Start, at),
                    egui::Event::PointerMoved(at),
                    button(at, true, egui::PointerButton::Primary),
                ],
            );
            timed(
                app,
                vec![
                    finger(3, egui::TouchPhase::End, at),
                    button(at, false, egui::PointerButton::Primary),
                    egui::Event::PointerGone,
                ],
            );
            timed(app, Vec::new());
            timed(app, Vec::new());
        };
        let count = |app: &App| {
            app.doc()
                .all_layers()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        for _ in 0..5 {
            timed(&mut app, Vec::new());
        }
        app.zoom_to_page();
        timed(&mut app, Vec::new());
        // No finger yet: no bars.
        app.select(vec![a]);
        timed(&mut app, Vec::new());
        assert!(app.touch_bar_shown.is_empty() || crate::files::ANDROID);
        // With a mouse too, when asked (#3456): the column shows with no
        // finger, and goes when the option is off again.
        app.settings.selection_bar_mouse = true;
        timed(&mut app, Vec::new());
        assert!(app
            .touch_bar_shown
            .iter()
            .any(|(c, _)| *c == BarCommand::Duplicate));
        app.settings.selection_bar_mouse = false;
        timed(&mut app, Vec::new());
        assert!(app.touch_bar_shown.is_empty() || crate::files::ANDROID);
        let on_a = app.view.to_screen(Point::new(35.0, 25.0));
        tap(&mut app, on_a);
        assert_eq!(app.selection, vec![a]);
        let at = |app: &App, cmd: BarCommand| {
            app.touch_bar_shown
                .iter()
                .find(|(c, _)| *c == cmd)
                .map(|(_, r)| r.center())
                .unwrap_or_else(|| panic!("{cmd:?} is shown: {:?}", app.touch_bar_shown))
        };
        let sel = app
            .view
            .rect_to_screen(app.selection_bounds().expect("bounds"));
        let dup = at(&app, BarCommand::Duplicate);
        assert!(dup.x > sel.right(), "beside the selection: {dup:?} {sel:?}");
        assert!(
            !app.touch_bar_shown
                .iter()
                .any(|(c, _)| *c == BarCommand::Combine),
            "one object: no bar over the drawing"
        );
        tap(&mut app, dup);
        assert_eq!(count(&app), 3, "Duplicate copied");
        // Two objects: the alignments show and align them.
        app.select(
            app.doc()
                .all_layers()
                .flat_map(|l| l.shapes.iter().map(|s| s.id))
                .take(2)
                .collect(),
        );
        timed(&mut app, Vec::new());
        timed(&mut app, Vec::new());
        let left = at(&app, BarCommand::Align(crate::ops::Align::Left));
        tap(&mut app, left);
        let lefts: Vec<f64> = app.selected_bounds().iter().map(|b| b.x0).collect();
        assert!(
            (lefts[0] - lefts[1]).abs() < 1e-6,
            "aligned left: {lefts:?}"
        );
        // A finger moves the first rectangle; a second finger's touch
        // makes the move leave a copy.
        app.select(vec![a]);
        timed(&mut app, Vec::new());
        let before = count(&app);
        let from = app.view.to_screen(Point::new(35.0, 25.0));
        timed(
            &mut app,
            vec![
                finger(5, egui::TouchPhase::Start, from),
                egui::Event::PointerMoved(from),
                button(from, true, egui::PointerButton::Primary),
            ],
        );
        let mut p = from;
        for _ in 0..4 {
            p += egui::vec2(0.0, 30.0);
            timed(
                &mut app,
                vec![
                    finger(5, egui::TouchPhase::Move, p),
                    egui::Event::PointerMoved(p),
                ],
            );
        }
        assert!(app.transforming(), "the finger moves the rectangle");
        let other = egui::pos2(1000.0, 300.0);
        timed(&mut app, vec![finger(9, egui::TouchPhase::Start, other)]);
        timed(&mut app, vec![finger(9, egui::TouchPhase::End, other)]);
        assert!(
            app.transforming(),
            "the second finger does not end the move"
        );
        assert!(app.drag_copy);
        timed(
            &mut app,
            vec![
                finger(5, egui::TouchPhase::End, p),
                button(p, false, egui::PointerButton::Primary),
                egui::Event::PointerGone,
            ],
        );
        timed(&mut app, Vec::new());
        assert_eq!(count(&app), before + 1, "the original stays, a copy moved");
        assert!(app.doc().shape(a).is_ok());
    }

    /// Shift, Ctrl and Alt for a finger (#1499): the keys on the drawing
    /// show once a finger touched the window (#1996); a tap on Shift holds
    /// it, so a finger's tap on a second object adds it to the selection
    /// and another tap takes it out again; a second tap on Shift lets it
    /// go, and a tap then selects one object only. Alt held from them
    /// does not put the bars in their customize mode. Delete there
    /// deletes; a tap of two fingers undoes, of three redoes, and a pinch
    /// does neither; Options > Display hides the keys.
    #[test]
    fn a_finger_holds_shift_from_the_keys_on_the_drawing_to_add_to_the_selection() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        app.settings.autocorrect.enabled = false;
        app.show_welcome = false;
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        let b = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(100.0, 10.0, 150.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(Vec::new());
        app.set_workspace(crate::app::Workspace::Touch);
        let clock = std::cell::Cell::new(0.0);
        // A frame as the app's raw input hook gives it: with the keys
        // held from the toolbar.
        let timed = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.05);
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            crate::touch_modifiers::fingers_on_keys(app, &mut input);
            app.touch_mods.apply(&ctx, &mut input);
            let mut out = ctx.run_ui(input, |ui| root(app, ui));
            out.textures_delta.clear();
        };
        let tap = |app: &mut App, at: egui::Pos2| {
            let touch = |phase| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(3),
                phase,
                pos: at,
                force: None,
            };
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::Start),
                    egui::Event::PointerMoved(at),
                    button(at, true, egui::PointerButton::Primary),
                ],
            );
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::End),
                    button(at, false, egui::PointerButton::Primary),
                    egui::Event::PointerGone,
                ],
            );
            timed(app, Vec::new());
        };
        // A click of a mouse: no finger.
        let click = |app: &mut App, at: egui::Pos2| {
            timed(
                app,
                vec![
                    egui::Event::PointerMoved(at),
                    button(at, true, egui::PointerButton::Primary),
                ],
            );
            timed(app, vec![button(at, false, egui::PointerButton::Primary)]);
            timed(app, Vec::new());
        };
        for _ in 0..5 {
            timed(&mut app, Vec::new());
        }
        app.zoom_to_page();
        timed(&mut app, Vec::new());
        let on_a = app.view.to_screen(Point::new(35.0, 25.0));
        let on_b = app.view.to_screen(Point::new(125.0, 25.0));
        // The first tap makes the touch screen known: the keys show.
        tap(&mut app, on_a);
        assert_eq!(app.selection, vec![a]);
        timed(&mut app, Vec::new());
        let key_at = |app: &App, id: &str| {
            let r = app
                .touch_keys_shown
                .iter()
                .find(|(k, _)| *k == id)
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("{id} is drawn on the drawing with a touch screen"));
            assert!(r.width() > 0.0, "{id} has a size");
            r.center()
        };
        // A finger's tap on a key is a key pressed and let go: nothing
        // stays held (#2362, keys, not switches).
        for id in ["shift", "ctrl", "alt"] {
            let key = key_at(&app, id);
            tap(&mut app, key);
            assert!(!app.touch_mods.any(), "{id}: {:?}", app.touch_mods);
        }
        // Shift clicked on with a mouse: a tap adds, a second tap on the
        // same object takes it out.
        let key = key_at(&app, "shift");
        click(&mut app, key);
        assert!(app.touch_mods.shift);
        tap(&mut app, on_b);
        assert_eq!(
            app.selection.len(),
            2,
            "Shift held adds: {:?}",
            app.selection
        );
        assert!(app.selection.contains(&a) && app.selection.contains(&b));
        tap(&mut app, on_a);
        assert_eq!(app.selection, vec![b], "Shift held takes out");
        // A finger's tap lets the clicked key go: a tap selects one
        // object again.
        let key = key_at(&app, "shift");
        tap(&mut app, key);
        assert!(!app.touch_mods.any());
        tap(&mut app, on_a);
        assert_eq!(app.selection, vec![a]);
        // Alt held from the toolbar: the bars stay out of their
        // customize mode, so the Alt button lets go on the next tap.
        let key = key_at(&app, "alt");
        click(&mut app, key);
        assert!(app.touch_mods.alt);
        assert!(ctx.input(|i| i.modifiers.alt));
        assert!(!crate::ui::bar_items::customizing(&app, &ctx));
        let key = key_at(&app, "alt");
        click(&mut app, key);
        assert!(!app.touch_mods.alt);
        // Ctrl is offered as well.
        let key = key_at(&app, "ctrl");
        click(&mut app, key);
        assert!(app.touch_mods.ctrl);
        let key = key_at(&app, "ctrl");
        click(&mut app, key);
        assert!(!app.touch_mods.any());
        // The keys sit over the drawing's bottom left corner, off the
        // Standard toolbar.
        let canvas = app.canvas_rect;
        for (id, r) in &app.touch_keys_shown {
            assert!(
                canvas.contains_rect(*r),
                "{id} {r:?} on the drawing {canvas:?}"
            );
            assert!(r.center().x < canvas.center().x && r.center().y > canvas.center().y);
        }
        assert!(
            !crate::ui::bar_items::items(&app, crate::ui::bar_items::ItemBar::Standard)
                .iter()
                .any(|i| ["shift", "ctrl", "alt"].contains(&i.as_str()))
        );
        // Delete deletes the selection.
        tap(&mut app, on_a);
        assert_eq!(app.selection, vec![a]);
        let key = key_at(&app, "delete");
        tap(&mut app, key);
        assert!(app.doc().find_shape(a).is_none(), "deleted");
        // Two fingers tapped together undo; three redo.
        let fingers = |app: &mut App, at: &[egui::Pos2], moved: egui::Vec2| {
            let touch = |id: u64, phase, pos| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(id),
                phase,
                pos,
                force: None,
            };
            timed(
                app,
                at.iter()
                    .enumerate()
                    .map(|(i, p)| touch(10 + i as u64, egui::TouchPhase::Start, *p))
                    .collect(),
            );
            timed(
                app,
                at.iter()
                    .enumerate()
                    .map(|(i, p)| touch(10 + i as u64, egui::TouchPhase::Move, *p + moved))
                    .collect(),
            );
            timed(
                app,
                at.iter()
                    .enumerate()
                    .map(|(i, p)| touch(10 + i as u64, egui::TouchPhase::End, *p + moved))
                    .collect(),
            );
            timed(app, Vec::new());
        };
        let page = app.view.to_screen(Point::new(100.0, 150.0));
        let two = [page, page + egui::vec2(60.0, 0.0)];
        fingers(&mut app, &two, egui::Vec2::ZERO);
        assert!(app.doc().find_shape(a).is_some(), "two fingers undo");
        let three = [
            page,
            page + egui::vec2(60.0, 0.0),
            page + egui::vec2(120.0, 0.0),
        ];
        fingers(&mut app, &three, egui::Vec2::ZERO);
        assert!(app.doc().find_shape(a).is_none(), "three fingers redo");
        // Two fingers that move (a pan or a pinch) undo nothing.
        fingers(&mut app, &two, egui::vec2(0.0, 80.0));
        assert!(app.doc().find_shape(a).is_none(), "a pan is no tap");
        // Off in Options > Display: no keys on the drawing.
        app.settings.touch_keys = false;
        timed(&mut app, Vec::new());
        assert!(app.touch_keys_shown.is_empty());
    }

    /// Ctrl held from the keys on the drawing keeps the Pen tool's lines
    /// and handles to the constrain angle, as the keyboard's Ctrl held
    /// down does (#2362).
    #[test]
    fn ctrl_from_the_keys_on_the_drawing_keeps_the_pen_to_the_constrain_angle() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        // Ctrl chosen as the constrain key (Options > Tools; Shift at first, #5655).
        app.settings.curves.constrain_key = crate::prefs::ConstrainKey::Ctrl;
        app.settings.autocorrect.enabled = false;
        app.show_welcome = false;
        app.set_workspace(crate::app::Workspace::Touch);
        let clock = std::cell::Cell::new(0.0);
        let timed = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.05);
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            crate::touch_modifiers::fingers_on_keys(app, &mut input);
            app.touch_mods.apply(&ctx, &mut input);
            let mut out = ctx.run_ui(input, |ui| root(app, ui));
            out.textures_delta.clear();
        };
        let touch = |phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(3),
            phase,
            pos,
            force: None,
        };
        let tap = |app: &mut App, at: egui::Pos2| {
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::Start, at),
                    egui::Event::PointerMoved(at),
                    button(at, true, egui::PointerButton::Primary),
                ],
            );
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::End, at),
                    button(at, false, egui::PointerButton::Primary),
                    egui::Event::PointerGone,
                ],
            );
            timed(app, Vec::new());
        };
        // A finger's drag, a frame for each step.
        let pull = |app: &mut App, from: egui::Pos2, to: egui::Pos2| {
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::Start, from),
                    egui::Event::PointerMoved(from),
                    button(from, true, egui::PointerButton::Primary),
                ],
            );
            for k in 1..=8 {
                let at = from + (to - from) * (k as f32 / 8.0);
                timed(
                    app,
                    vec![
                        touch(egui::TouchPhase::Move, at),
                        egui::Event::PointerMoved(at),
                    ],
                );
            }
            timed(
                app,
                vec![
                    touch(egui::TouchPhase::End, to),
                    button(to, false, egui::PointerButton::Primary),
                    egui::Event::PointerGone,
                ],
            );
            timed(app, Vec::new());
        };
        for _ in 0..5 {
            timed(&mut app, Vec::new());
        }
        app.zoom_to_page();
        timed(&mut app, Vec::new());
        // A first tap off the page makes the touch screen known.
        {
            let at = app.view.to_screen(Point::new(150.0, 200.0));
            tap(&mut app, at);
        }
        app.set_tool(crate::tools::Tool::Pen);
        timed(&mut app, Vec::new());
        let ctrl = app
            .touch_keys_shown
            .iter()
            .find(|(k, _)| *k == "ctrl")
            .map(|(_, r)| r.center())
            .expect("the Ctrl key is on the drawing");
        // Held down by a click of a mouse until the next click or tap.
        timed(
            &mut app,
            vec![
                egui::Event::PointerMoved(ctrl),
                button(ctrl, true, egui::PointerButton::Primary),
            ],
        );
        timed(
            &mut app,
            vec![button(ctrl, false, egui::PointerButton::Primary)],
        );
        timed(&mut app, Vec::new());
        assert!(app.touch_mods.ctrl);
        assert!(ctx.input(|i| app.constrain_held(&i.modifiers)));
        // Two taps a little off the level: a level line.
        {
            let at = app.view.to_screen(Point::new(50.0, 50.0));
            tap(&mut app, at);
        }
        {
            let at = app.view.to_screen(Point::new(110.0, 53.0));
            tap(&mut app, at);
        }
        let nodes: Vec<Point> = app
            .curve
            .as_ref()
            .expect("a line being drawn")
            .nodes
            .iter()
            .map(|n| n.0)
            .collect();
        assert_eq!(nodes.len(), 2, "{nodes:?}");
        assert!((nodes[0].y - nodes[1].y).abs() < 1e-6, "level: {nodes:?}");
        // A handle pulled a little off the level: level too.
        let from = app.view.to_screen(Point::new(160.0, 50.0));
        let to = app.view.to_screen(Point::new(190.0, 53.0));
        pull(&mut app, from, to);
        let c = app.curve.as_ref().expect("a curve being drawn");
        let (node, handle) = c.nodes.last().copied().expect("the node pulled");
        let handle = handle.expect("a handle pulled from the node");
        assert!(
            (handle.y - node.y).abs() < 1e-6,
            "level handle: {node:?} {handle:?}"
        );
        // Let go.
        tap(&mut app, ctrl);
        assert!(!app.touch_mods.any());
        app.finish_curve();
        assert!(app.curve.is_none());
        // Ctrl held down by one finger while another taps: held as a key
        // is, not a pan of two fingers, and let go with the finger.
        let finger = |id: u64, phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        };
        let view = app.view;
        timed(
            &mut app,
            vec![
                finger(7, egui::TouchPhase::Start, ctrl),
                egui::Event::PointerMoved(ctrl),
                button(ctrl, true, egui::PointerButton::Primary),
            ],
        );
        assert!(app.touch_mods.held(crate::touch_modifiers::ModKey::Ctrl));
        assert!(!app.touch_mods.ctrl, "held, not tapped on");
        // The second finger: touch events only, the pointer follows the
        // first one.
        for at in [Point::new(50.0, 150.0), Point::new(110.0, 154.0)] {
            let at = app.view.to_screen(at);
            timed(&mut app, vec![finger(8, egui::TouchPhase::Start, at)]);
            timed(&mut app, vec![finger(8, egui::TouchPhase::End, at)]);
            timed(&mut app, Vec::new());
        }
        assert_eq!(app.view.zoom, view.zoom, "no pinch");
        assert_eq!(app.view.origin, view.origin, "no pan");
        let nodes: Vec<Point> = app
            .curve
            .as_ref()
            .expect("a line drawn by the second finger")
            .nodes
            .iter()
            .map(|n| n.0)
            .collect();
        assert_eq!(nodes.len(), 2, "{nodes:?}");
        assert!((nodes[0].y - nodes[1].y).abs() < 1e-6, "level: {nodes:?}");
        // The first finger lifts: Ctrl is let go, not left on.
        timed(
            &mut app,
            vec![
                finger(7, egui::TouchPhase::End, ctrl),
                button(ctrl, false, egui::PointerButton::Primary),
                egui::Event::PointerGone,
            ],
        );
        timed(&mut app, Vec::new());
        assert!(!app.touch_mods.any(), "{:?}", app.touch_mods);
        assert!(!ctx.input(|i| i.modifiers.ctrl));
        // A plain tap on the key leaves nothing held: a key, not a
        // switch.
        tap(&mut app, ctrl);
        assert!(!app.touch_mods.any(), "{:?}", app.touch_mods);
        // Two quick taps lock it down until the next tap, as a phone
        // keyboard's Shift (#3101, #3102); taps far apart do not.
        for _ in 0..10 {
            timed(&mut app, Vec::new());
        }
        tap(&mut app, ctrl);
        for _ in 0..10 {
            timed(&mut app, Vec::new());
        }
        tap(&mut app, ctrl);
        assert!(!app.touch_mods.any(), "slow taps: {:?}", app.touch_mods);
        tap(&mut app, ctrl);
        assert!(app.touch_mods.ctrl, "double tap locks: {:?}", app.touch_mods);
        assert!(ctx.input(|i| i.modifiers.ctrl));
        // Locked: it stays down while another finger taps.
        let at = app.view.to_screen(Point::new(150.0, 220.0));
        timed(&mut app, vec![finger(9, egui::TouchPhase::Start, at)]);
        timed(&mut app, vec![finger(9, egui::TouchPhase::End, at)]);
        timed(&mut app, Vec::new());
        assert!(app.touch_mods.ctrl);
        // The next tap lets it go, and does not start a double tap.
        tap(&mut app, ctrl);
        assert!(!app.touch_mods.any(), "{:?}", app.touch_mods);
        tap(&mut app, ctrl);
        assert!(!app.touch_mods.any(), "{:?}", app.touch_mods);
        tap(&mut app, ctrl);
        assert!(app.touch_mods.ctrl, "{:?}", app.touch_mods);
    }

    /// Ctrl held from the keys on the drawing by one finger while another
    /// drags works in the tools that drag as it does with the Pen's taps
    /// (#2362): the Rectangle tool's preview stays square while the
    /// finger drags, and the Pick tool moves an object level.
    #[test]
    fn ctrl_held_by_a_finger_constrains_the_rectangle_and_pick_drags() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.show_welcome = false;
        app.set_workspace(crate::app::Workspace::Touch);
        let clock = std::cell::Cell::new(0.0);
        let timed = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.05);
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            crate::touch_modifiers::fingers_on_keys(app, &mut input);
            app.touch_mods.apply(&ctx, &mut input);
            let mut out = ctx.run_ui(input, |ui| root(app, ui));
            out.textures_delta.clear();
        };
        let finger = |id: u64, phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        };
        for _ in 0..5 {
            timed(&mut app, Vec::new());
        }
        app.zoom_to_page();
        timed(&mut app, Vec::new());
        // A first tap off the page makes the touch screen known.
        {
            let at = app.view.to_screen(Point::new(150.0, 200.0));
            timed(
                &mut app,
                vec![
                    finger(3, egui::TouchPhase::Start, at),
                    egui::Event::PointerMoved(at),
                    button(at, true, egui::PointerButton::Primary),
                ],
            );
            timed(
                &mut app,
                vec![
                    finger(3, egui::TouchPhase::End, at),
                    button(at, false, egui::PointerButton::Primary),
                    egui::Event::PointerGone,
                ],
            );
            timed(&mut app, Vec::new());
        }
        app.set_tool(crate::tools::Tool::Rectangle);
        timed(&mut app, Vec::new());
        let ctrl = app
            .touch_keys_shown
            .iter()
            .find(|(k, _)| *k == "ctrl")
            .map(|(_, r)| r.center())
            .expect("the Ctrl key is on the drawing");
        // The first finger on Ctrl: the frame's pointer follows it.
        timed(
            &mut app,
            vec![
                finger(7, egui::TouchPhase::Start, ctrl),
                egui::Event::PointerMoved(ctrl),
                button(ctrl, true, egui::PointerButton::Primary),
            ],
        );
        assert!(app.touch_mods.held(crate::touch_modifiers::ModKey::Ctrl));
        // The second finger drags a box twice as wide as it is high.
        let from = app.view.to_screen(Point::new(40.0, 40.0));
        let to = app.view.to_screen(Point::new(100.0, 70.0));
        timed(&mut app, vec![finger(8, egui::TouchPhase::Start, from)]);
        let square = |app: &App| match app.drag {
            crate::app::Drag::Box { start, current, .. } => {
                let d = current - start;
                Some((d.x.abs() - d.y.abs()).abs() < 1e-6 && d.x.abs() > 1.0)
            }
            _ => None,
        };
        let mut seen = Vec::new();
        for k in 1..=8 {
            let at = from + (to - from) * (k as f32 / 8.0);
            timed(&mut app, vec![finger(8, egui::TouchPhase::Move, at)]);
            seen.push(square(&app));
        }
        assert!(
            seen.iter().any(|s| s.is_some()),
            "the second finger drags a box: {seen:?}"
        );
        assert!(
            seen.iter().flatten().all(|s| *s),
            "the preview stays square while Ctrl is held: {seen:?}"
        );
        assert!(app.box_regular, "drawn as a regular box");
        timed(&mut app, vec![finger(8, egui::TouchPhase::End, to)]);
        timed(&mut app, Vec::new());
        // The Pick tool: the box just drawn, dragged a little off the
        // level by the second finger, moves level while Ctrl is held.
        let id = *app.selection.first().expect("the rectangle drawn");
        let before = app.doc().shape(id).expect("shape").1.bounds();
        app.set_tool(crate::tools::Tool::Pick);
        timed(&mut app, Vec::new());
        let from = app.view.to_screen(before.center());
        let to = app
            .view
            .to_screen(before.center() + tracedraw_core::geometry::Vec2::new(40.0, 6.0));
        timed(&mut app, vec![finger(9, egui::TouchPhase::Start, from)]);
        for k in 1..=8 {
            let at = from + (to - from) * (k as f32 / 8.0);
            timed(&mut app, vec![finger(9, egui::TouchPhase::Move, at)]);
        }
        timed(&mut app, vec![finger(9, egui::TouchPhase::End, to)]);
        timed(&mut app, Vec::new());
        let after = app.doc().shape(id).expect("shape").1.bounds();
        assert!(after.x0 - before.x0 > 30.0, "moved: {before:?} {after:?}");
        assert!(
            (after.y0 - before.y0).abs() < 1e-6,
            "level: {before:?} {after:?}"
        );
        timed(
            &mut app,
            vec![
                finger(7, egui::TouchPhase::End, ctrl),
                button(ctrl, false, egui::PointerButton::Primary),
                egui::Event::PointerGone,
            ],
        );
        timed(&mut app, Vec::new());
        assert!(!app.touch_mods.any(), "{:?}", app.touch_mods);
    }

    /// Without a touch screen the keys on the drawing are not drawn: the
    /// desktop keeps its look; a Standard toolbar kept from 0.42 with
    /// Shift, Ctrl and Alt on it draws nothing in their place.
    #[test]
    fn the_keys_on_the_drawing_need_a_touch_screen() {
        use crate::ui::bar_items::{items, set_items, ItemBar};
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let mut kept = items(&app, ItemBar::Standard);
        kept.insert(4, "shift".into());
        set_items(&mut app, ItemBar::Standard, kept);
        for _ in 0..3 {
            frame(&ctx, &mut app);
        }
        assert!(app.touch_keys_shown.is_empty());
        let slot = app
            .shown_bar_slots
            .iter()
            .find(|s| s.bar == ItemBar::Standard)
            .expect("the Standard toolbar is drawn")
            .clone();
        assert_eq!(slot.items[4].width(), 0.0, "shift draws nothing");
    }

    /// One frame on a screen of `dp` system points (a phone or a tablet,
    /// at one pixel a point), the monitor being that screen.
    fn screen_frame(ctx: &egui::Context, app: &mut App, dp: egui::Vec2) {
        let zoom = ctx.zoom_factor();
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, dp / zoom)),
            ..Default::default()
        };
        let vp = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp.native_pixels_per_point = Some(1.0);
        vp.monitor_size = Some(dp / zoom);
        let mut out = ctx.run_ui(input, |ui| root(app, ui));
        out.textures_delta.clear();
    }

    /// What the last frame cut off at the screen's edge: a control that
    /// shows in part and reaches past an edge of the screen with its
    /// visible part running up to that edge (a control a bar or a scroll
    /// area clips inside the screen is reachable: the bar's « and » or
    /// the scroll bring it into view; one out of sight altogether is one
    /// a bar slides away), the main window's layout reaching past the
    /// screen (panels taller or wider than it), and a window or pop-up
    /// reaching past it.
    fn cut_off(ctx: &egui::Context) -> Vec<String> {
        let screen = ctx.content_rect().expand(0.5);
        let mut out = Vec::new();
        let windows: Vec<egui::LayerId> = ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| matches!(l.order, egui::Order::Middle | egui::Order::Foreground))
                .collect()
        });
        for layer in windows {
            if let Some(r) = ctx.memory(|m| m.area_rect(layer.id)) {
                if r.is_positive() && !screen.contains_rect(r) {
                    out.push(format!("window {:?} {r:?}", layer.id.short_debug_format()));
                }
            }
        }
        ctx.viewport(|v| {
            if let Some(r) = v.prev_pass.root_ui_min_rect {
                if !screen.contains_rect(r) {
                    out.push(format!("the main window's layout {r:?}"));
                }
            }
            for (layer, widgets) in v.prev_pass.widgets.layers() {
                for w in widgets {
                    // Controls; the areas that hold them (a bar's whole
                    // length, a panel) only sense the pointer over them.
                    if !(w.sense.senses_click() || w.sense.senses_drag()) {
                        continue;
                    }
                    let seen = w.interact_rect.intersect(screen);
                    if seen.width() < 1.0 || seen.height() < 1.0 {
                        continue;
                    }
                    let edge = screen.shrink(1.0);
                    let cut = (w.rect.left() < screen.left() && seen.left() <= edge.left())
                        || (w.rect.right() > screen.right() && seen.right() >= edge.right())
                        || (w.rect.top() < screen.top() && seen.top() <= edge.top())
                        || (w.rect.bottom() > screen.bottom() && seen.bottom() >= edge.bottom());
                    if cut {
                        out.push(format!(
                            "{:?} {:?} {:?}",
                            layer.order,
                            w.id.short_debug_format(),
                            w.rect
                        ));
                    }
                }
            }
        });
        out
    }

    /// The phone layout (#1301, #1497, #1691): at 360 x 640 and 412 x 915
    /// dp, upright and turned, in the Touch workspace a fresh Android
    /// install starts in, nothing is cut off at the screen's edge on the
    /// Welcome Screen, with a drawing and its selection, with the dockers
    /// open (a sheet) or the New Document dialog; every menu can be
    /// reached (the titles that do not fit are under »). An 800 x 1280
    /// tablet keeps the layout it had: the Touch size, the dockers as a
    /// column beside the drawing, the whole menu bar when turned (upright,
    /// at the Touch size, the last titles go under » too), and nothing is
    /// cut off there either.
    #[test]
    fn phones_fit_and_tablets_keep_their_layout() {
        let menu_bar = |ctx: &egui::Context| {
            ctx.data(|d| {
                d.get_temp::<(Vec<egui::Rect>, usize)>(egui::Id::new(menus::MENU_BAR_LAYOUT))
            })
            .expect("the menu bar was drawn")
        };
        for (w, h, phone) in [
            (360.0, 640.0, true),
            (640.0, 360.0, true),
            (412.0, 915.0, true),
            (915.0, 412.0, true),
            (800.0, 1280.0, false),
            (1280.0, 800.0, false),
        ] {
            let dp = egui::vec2(w, h);
            let ctx = crate::theme::ui_context();
            ctx.options_mut(|o| o.tessellation_options.round_text_to_pixels = true);
            let mut app = mixed_app();
            app.set_workspace(crate::app::Workspace::Touch);
            let settle = |ctx: &egui::Context, app: &mut App| {
                for _ in 0..6 {
                    screen_frame(ctx, app, dp);
                }
            };
            // The Welcome Screen, with recent documents.
            app.settings.recent_files = (1..=3)
                .map(|i| std::path::PathBuf::from(format!("/no/such/folder/drawing {i}.cdr")))
                .collect();
            app.show_welcome = true;
            settle(&ctx, &mut app);
            assert_eq!(phone::phone(), phone, "{w} x {h}");
            let size = crate::settings::effective_ui_size(&app.settings);
            if phone {
                assert!((size - 1.0).abs() < 1e-6, "no Touch enlargement on a phone");
            } else {
                assert!(
                    (size - crate::settings::TOUCH_SCALE).abs() < 1e-6,
                    "{w} x {h}"
                );
            }
            let bad = cut_off(&ctx);
            assert!(bad.is_empty(), "{w} x {h}, Welcome Screen: {bad:#?}");
            // A drawing, its objects selected.
            app.show_welcome = false;
            app.select_all();
            settle(&ctx, &mut app);
            let bad = cut_off(&ctx);
            assert!(bad.is_empty(), "{w} x {h}, drawing: {bad:#?}");
            // Every menu: its title on the screen, or under » (the last
            // title) on a phone.
            let (titles, more) = menu_bar(&ctx);
            let screen = ctx.content_rect().expand(0.5);
            assert!(
                titles.iter().all(|r| screen.contains_rect(*r)),
                "{w} x {h}: {titles:?}"
            );
            let shown = titles.len() - usize::from(more > 0);
            assert_eq!(shown + more, menus::all_menus().len(), "{w} x {h}");
            if !phone && w > h {
                assert_eq!(more, 0, "{w} x {h}: a tablet's menu bar keeps every title");
            }
            // The dockers.
            app.show_dockers = true;
            app.docker_tab = DockerTab::Properties;
            settle(&ctx, &mut app);
            let bad = cut_off(&ctx);
            assert!(bad.is_empty(), "{w} x {h}, dockers: {bad:#?}");
            // A sheet over the room on a phone, a column on a tablet.
            let columns = ctx
                .data(|d| {
                    d.get_temp::<Vec<(crate::app::DockerPlace, egui::Rect)>>(egui::Id::new(
                        dockers::DOCKER_COLUMNS,
                    ))
                })
                .expect("the docker columns were laid out");
            let width = columns.iter().map(|(_, r)| r.width()).fold(0.0, f32::max);
            let screen_w = ctx.content_rect().width();
            assert_eq!(width > 0.7 * screen_w, phone, "{w} x {h}: dockers {width}");
            app.show_dockers = false;
            // The New Document dialog.
            app.request_new_document();
            settle(&ctx, &mut app);
            let bad = cut_off(&ctx);
            assert!(bad.is_empty(), "{w} x {h}, New Document: {bad:#?}");
            app.dialog = crate::ui::dialogs::Dialog::None;
            phone::set_phone(false);
        }
    }

    /// On a phone the standard toolbar is longer than the screen: a
    /// finger dragged along it slides it with the finger, and the buttons
    /// stay where the finger left them (#1997).
    #[test]
    fn a_finger_slides_the_standard_toolbar_on_a_phone() {
        let dp = egui::vec2(360.0, 640.0);
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.set_workspace(crate::app::Workspace::Touch);
        app.show_welcome = false;
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.02);
            let zoom = ctx.zoom_factor();
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, dp / zoom)),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let vp = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            vp.native_pixels_per_point = Some(1.0);
            vp.monitor_size = Some(dp / zoom);
            let mut out = ctx.run_ui(input, |ui| root(app, ui));
            out.textures_delta.clear();
        };

        let touch = |phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(2),
            phase,
            pos,
            force: None,
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // A finger (or, without `finger`, the mouse) down at `from`, moved
        // to `to` in `steps`; `lift` lets go there, else it stays down.
        let drag = |app: &mut App,
                    from: egui::Pos2,
                    to: egui::Pos2,
                    steps: usize,
                    finger: bool,
                    lift: bool| {
            let mut events = vec![egui::Event::PointerMoved(from), press(from, true)];
            if finger {
                events.insert(0, touch(egui::TouchPhase::Start, from));
            }
            frame(app, events);
            for k in 1..=steps {
                let p = from + (to - from) * (k as f32 / steps as f32);
                let mut events = vec![egui::Event::PointerMoved(p)];
                if finger {
                    events.insert(0, touch(egui::TouchPhase::Move, p));
                }
                frame(app, events);
            }
            if lift {
                let mut events = vec![press(to, false), egui::Event::PointerGone];
                if finger {
                    events.insert(0, touch(egui::TouchPhase::End, to));
                }
                frame(app, events);
                frame(app, Vec::new());
            }
        };

        for _ in 0..6 {
            frame(&mut app, Vec::new());
        }
        assert!(phone::phone());
        let slot = |app: &App| {
            app.shown_bar_slots
                .iter()
                .find(|s| s.bar == crate::ui::bar_items::ItemBar::Standard)
                .cloned()
                .expect("the Standard toolbar is drawn")
        };
        let before = slot(&app);
        let screen_w = ctx.content_rect().width();
        assert!(
            before.rect.right() > screen_w,
            "the bar is longer than the screen: {:?}",
            before.rect
        );
        // A button shown whole near the bar's start.
        let (i, item) = before
            .items
            .iter()
            .enumerate()
            .find(|(_, r)| r.width() > 10.0 && r.left() > 30.0 && r.right() < screen_w - 60.0)
            .map(|(i, r)| (i, *r))
            .expect("a button in view");
        let from = item.center();
        drag(&mut app, from, from - egui::vec2(80.0, 0.0), 8, true, true);
        let after = slot(&app).items[i];
        assert!(
            (after.min.x - (item.min.x - 70.0)).abs() < 0.5,
            "{after:?} from {item:?}"
        );
        assert_eq!(after.min.y, item.min.y);
        phone::set_phone(false);
    }

    fn key(ctx: &egui::Context, app: &mut App, key: egui::Key, modifiers: egui::Modifiers) {
        // Press and release inside one frame, with the modifiers released
        // too: what a fast typist or a test driver produces.
        frame_with(
            ctx,
            app,
            vec![
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }

    fn shape_count(app: &App) -> usize {
        app.doc().pages[0]
            .layers
            .iter()
            .map(|l| l.shapes.len())
            .sum()
    }

    /// Shortcuts take the modifiers of each key press: Ctrl+Shift+Z redoes
    /// without also undoing, and a Ctrl+E released within the frame is the
    /// Export shortcut, not the plain E (align centres).
    #[test]
    fn shortcuts_use_the_modifiers_of_each_key_press() {
        use egui::{Key, Modifiers};
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        frame(&ctx, &mut app);
        let first = app.doc().pages[0].layers[0].shapes[0].id;
        app.select(vec![first]);
        let n0 = shape_count(&app);
        key(&ctx, &mut app, Key::D, Modifiers::COMMAND);
        assert_eq!(shape_count(&app), n0 + 1, "Ctrl+D duplicates");
        key(&ctx, &mut app, Key::Z, Modifiers::COMMAND);
        assert_eq!(shape_count(&app), n0, "Ctrl+Z undoes");
        key(
            &ctx,
            &mut app,
            Key::Z,
            Modifiers::COMMAND | Modifiers::SHIFT,
        );
        assert_eq!(shape_count(&app), n0 + 1, "Ctrl+Shift+Z redoes only");
        app.select(vec![first]);
        let before = app.selection_bounds();
        // Export asks for the file first, then shows the options.
        crate::files::test_save::answer(Some(std::env::temp_dir().join("td-keys")));
        key(&ctx, &mut app, Key::E, Modifiers::COMMAND);
        crate::files::test_save::finish(&mut app);
        assert!(
            matches!(app.dialog, crate::ui::dialogs::Dialog::Export(_)),
            "Ctrl+E opens Export"
        );
        assert_eq!(app.selection_bounds(), before, "and does not align");
        app.dialog = crate::ui::dialogs::Dialog::None;
        // Arrows nudge by the nudge distance, Shift by the super nudge and
        // Ctrl by the micro nudge distance.
        let b0 = app.selection_bounds().unwrap_or_default();
        key(&ctx, &mut app, Key::ArrowRight, Modifiers::NONE);
        key(&ctx, &mut app, Key::ArrowRight, Modifiers::SHIFT);
        key(&ctx, &mut app, Key::ArrowRight, Modifiers::COMMAND);
        let b1 = app.selection_bounds().unwrap_or_default();
        let moved = b1.x0 - b0.x0;
        let want = app.nudge_mm + app.settings.super_nudge_mm + app.settings.micro_nudge_mm;
        assert!((moved - want).abs() < 1e-6, "moved {moved}, want {want}");
        // Esc with a menu open closes the menu and keeps the selection;
        // with nothing open it deselects.
        egui::Popup::open_id(&ctx, egui::Id::new("some_menu"));
        key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
        assert!(!app.selection.is_empty(), "Esc closed a menu only");
        egui::Popup::close_all(&ctx);
        key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
        assert!(app.selection.is_empty());
    }

    /// A picture imported is one undo step, Import: Ctrl+Z takes it away
    /// at once and Ctrl+Shift+Z brings it back (#5882: its link to the
    /// file was a step of its own, so the first Ctrl+Z seemed to do
    /// nothing).
    #[test]
    fn a_picture_imported_goes_and_comes_back_with_one_key_each() {
        use egui::{Key, Modifiers};
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.settings.formats.import_link_pictures = true;
        app.show_welcome = false;
        frame(&ctx, &mut app);
        let dir = std::env::temp_dir().join("td-import-undo-5882");
        std::fs::create_dir_all(&dir).expect("dir");
        let png = dir.join("picture.png");
        image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 30, 30, 255]))
            .save(&png)
            .expect("png");
        let n0 = shape_count(&app);
        app.import_picked_many(vec![png]);
        frame(&ctx, &mut app);
        let at = app.canvas_rect.center();
        click(&ctx, &mut app, at, egui::PointerButton::Primary);
        assert_eq!(shape_count(&app), n0 + 1, "placed");
        let id = app.selection[0];
        assert!(app.bitmap_link(id).is_some(), "linked to its file");
        assert_eq!(app.engine.undo_label(), Some("Import"));
        key(&ctx, &mut app, Key::Z, Modifiers::COMMAND);
        assert_eq!(shape_count(&app), n0, "one Ctrl+Z takes it away");
        assert_eq!(app.engine.redo_label(), Some("Import"));
        key(
            &ctx,
            &mut app,
            Key::Z,
            Modifiers::COMMAND | Modifiers::SHIFT,
        );
        assert_eq!(shape_count(&app), n0 + 1, "one Ctrl+Shift+Z brings it back");
        assert!(app.bitmap_link(id).is_some(), "with its link");
        assert_eq!(app.engine.redo_label(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The browser reports its dark mode as the system theme: the
    /// interface keeps the chosen theme (Light at first) all the same.
    #[test]
    fn the_system_dark_mode_does_not_change_the_theme() {
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                system_theme: Some(egui::Theme::Dark),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(&mut app, ui));
            out.textures_delta.clear();
        }
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.global_style().visuals.dark_mode);
        assert_eq!(crate::theme::theme(), crate::theme::Theme::Light);
        assert_eq!(
            ctx.global_style().visuals.panel_fill,
            crate::theme::visuals().panel_fill
        );
    }

    /// With Interactive Fill and a colour node picked, the node bar opens
    /// under the node.
    #[test]
    fn the_node_bar_opens_under_a_picked_fill_node() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.apply_fill(tracedraw_core::Fill::linear(
            tracedraw_core::Color::BLACK,
            tracedraw_core::Color::WHITE,
            0.0,
        ));
        app.tool = crate::tools::Tool::InteractiveFill;
        frame(&ctx, &mut app);
        let bar = egui::Id::new("fill_node_bar");
        assert!(ctx.memory(|m| m.area_rect(bar)).is_none());
        app.fill_node = Some(0);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let r = ctx.memory(|m| m.area_rect(bar)).expect("node bar");
        let (_, f, b) = app.selected_fountain().expect("fountain");
        let start = crate::fill_tool::fountain_handles(&f, b)[0].1;
        let at = app.view.to_screen(start);
        assert!(
            r.top() > at.y && (r.left() - at.x).abs() < 20.0,
            "{r:?} {at:?}"
        );
    }

    /// The node bar of Interactive Fill is compact (#2507: it was as
    /// wide as the window allowed) and its transparency is the selected
    /// node's own: that colour of the fill fades, the other node and
    /// the object as a whole stay opaque (#2827: it set the object's
    /// uniform transparency, so everything faded).
    #[test]
    fn the_node_bar_is_compact_and_sets_the_nodes_transparency() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.apply_fill(tracedraw_core::Fill::linear(
            tracedraw_core::Color::BLACK,
            tracedraw_core::Color::WHITE,
            0.0,
        ));
        app.tool = crate::tools::Tool::InteractiveFill;
        app.fill_node = Some(0);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let bar = egui::Id::new("fill_node_bar");
        let r = ctx.memory(|m| m.area_rect(bar)).expect("node bar");
        assert!(r.width() < 320.0, "compact: {r:?}");
        // Along the slider's groove, left of its number box.
        let groove_end = r.right() - 4.0 - crate::ui::field::DEFAULT_WIDTH - 6.0;
        let y = r.top() + 9.0;
        drag(
            &ctx,
            &mut app,
            egui::pos2(groove_end - 66.0, y),
            egui::pos2(groove_end - 20.0, y),
        );
        let s = app.doc().find_shape(id).expect("rect");
        let t = crate::mixed::ShapeTransparency::of(s);
        assert_eq!(t.amount, 0.0, "the object stays opaque: {t:?}");
        assert_eq!(s.opacity, 1.0);
        // The node alone is see-through; the other one is not.
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert!(f.stops[0].opacity < 0.7, "{}", f.stops[0].opacity);
        assert_eq!(f.stops[1].opacity, 1.0);
        assert_eq!(app.engine.undo_label(), Some("Fill"));
        // The bar shows the node's value again on the next frame.
        frame(&ctx, &mut app);
        assert!(ctx.memory(|m| m.area_rect(bar)).is_some());
    }

    /// #2508: with Interactive Fill a click on an object picks it and
    /// shows its fill at once, also where the line of the fill selected
    /// before runs over it (the click was taken by that line and nothing
    /// happened).
    #[test]
    fn interactive_fill_click_picks_the_object_over_the_selected_fill_line() {
        use tracedraw_core::{Color, Command, Fill};
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let mk = |app: &mut App, r: Rect, fill: Fill| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.run(Command::SetFill {
                shapes: vec![id],
                fill,
            });
            id
        };
        let a = mk(
            &mut app,
            Rect::new(10.0, 10.0, 110.0, 40.0),
            Fill::linear(Color::BLACK, Color::WHITE, 0.0),
        );
        // On top of the middle of the first, across its fill's line.
        let b = mk(
            &mut app,
            Rect::new(75.0, 15.0, 95.0, 35.0),
            Fill::radial(Color::rgb8(255, 0, 0), Color::WHITE),
        );
        app.set_tool(crate::tools::Tool::InteractiveFill);
        app.select(vec![a]);
        frame(&ctx, &mut app);
        // On the line, away from its nodes and its midpoint slider.
        let on_line = tracedraw_core::geometry::Point::new(85.0, 25.0);
        assert!(app.fountain_line_at(on_line).is_some());
        assert!(app.fountain_handle_at(on_line).is_none());
        let at = app.view.to_screen(on_line);
        click(&ctx, &mut app, at, egui::PointerButton::Primary);
        assert_eq!(app.selection, vec![b]);
        assert_eq!(app.selected_fountain().map(|f| f.0), Some(b));
    }

    /// The window draws with the toolbox at every button size and with
    /// captions, docked on a side, along the top and floating; the
    /// measured captions widen the toolbox column.
    #[test]
    fn the_toolbox_draws_at_every_size_and_with_captions() {
        let _sizes = crate::theme::button_sizes_lock();
        use crate::settings::{ButtonSize, Captions};
        use crate::ui::bars::{Bar, Dock};
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = false;
        let plain = {
            frame(&ctx, &mut app);
            crate::ui::toolbox::column_width(&app)
        };
        for size in ButtonSize::ALL {
            app.settings.button_size = size;
            for own in [None, Some(ButtonSize::Small)] {
                app.settings.toolbox_button_size = own;
                for captions in Captions::ALL {
                    app.settings.toolbox_captions = captions;
                    for dock in [Dock::Left, Dock::Top, Dock::Floating] {
                        crate::ui::bars::move_bar(&mut app, Bar::Toolbox, dock, None);
                        frame(&ctx, &mut app);
                        frame(&ctx, &mut app);
                    }
                }
            }
        }
        app.settings.button_size = ButtonSize::Medium;
        app.settings.toolbox_button_size = None;
        app.settings.toolbox_captions = Captions::CaptionRight;
        crate::ui::bars::move_bar(&mut app, Bar::Toolbox, Dock::Left, None);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(app.toolbox_caption_w > 30.0, "{}", app.toolbox_caption_w);
        assert!(crate::ui::toolbox::column_width(&app) > plain + 30.0);
        // Back to the default size the plain width was measured at.
        app.settings.button_size = ButtonSize::default();
        crate::ui::toolbox::reset_toolbox(&mut app);
        frame(&ctx, &mut app);
        assert_eq!(crate::ui::toolbox::column_width(&app), plain);
    }

    /// The whole window draws with every docker tab, every tool and every
    /// kind of selection, including while a text is being edited.
    #[test]
    fn window_draws_with_every_docker_tool_and_selection() {
        let ctx = crate::theme::ui_context();
        let mut app = mixed_app();
        app.show_welcome = true;
        frame(&ctx, &mut app);
        app.show_welcome = false;
        app.show_dockers = true;
        for tab in DockerTab::ALL {
            app.docker_tab = tab;
            frame(&ctx, &mut app);
            frame(&ctx, &mut app);
        }
        app.docker_tab = DockerTab::Properties;
        for tool in Tool::ALL {
            app.set_tool(tool);
            frame(&ctx, &mut app);
        }
        app.set_tool(Tool::Pick);
        // One kind at a time: the property bar and dockers specialise.
        let ids: Vec<_> = app.doc().pages[0]
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter().map(|s| s.id))
            .collect();
        for id in ids {
            app.select(vec![id]);
            frame(&ctx, &mut app);
            app.docker_tab = DockerTab::Objects;
            frame(&ctx, &mut app);
            app.docker_tab = DockerTab::Properties;
        }
        app.select(Vec::new());
        frame(&ctx, &mut app);
        // Editing text, with a selection inside it.
        app.edit_selected_text();
        if let Some(s) = app.text_shapes().first() {
            let id = s.id;
            app.begin_text_edit(id);
        }
        app.text_select_all();
        app.set_tool(Tool::Text);
        frame(&ctx, &mut app);
        app.finish_text();
        assert!(!app.doc().pages.is_empty());
    }

    /// The property bar has a button beside the font size that opens the
    /// axis sliders of the selected text's variable font (#870): a click
    /// on a slider sets the axis on the text, a click outside closes it,
    /// and for a static font the button is there but opens nothing.
    #[test]
    fn the_font_size_has_a_button_for_variable_font_axes() {
        use crate::ui::text_docker::{font_axes_button_rect, font_axes_popup_rect};
        use tracedraw_core::{ParagraphStyle, TextAlign, TextSpan};
        let quicksand = include_bytes!("../../../../crates/text/testdata/Quicksand-VF.ttf");
        let _ = tracedraw_text::fonts().add_fonts(vec![quicksand.to_vec()]);
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let text = |app: &mut App, family: &str, y: f64| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", family, 24.0)],
                origin: Point::new(20.0, y),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text")
        };
        let variable = text(&mut app, "Quicksand", 40.0);
        let fixed = text(&mut app, "Selawik", 80.0);
        let wght = |app: &App| match app.doc().find_shape(variable).map(|s| s.kind.clone()) {
            Some(ShapeKind::Text { spans, .. }) => spans[0].variation("wght"),
            _ => None,
        };
        app.set_tool(Tool::Pick);
        app.select(vec![variable]);
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        let button = font_axes_button_rect(&ctx, "propbar").expect("the button is on the bar");
        assert!(!egui::Popup::is_any_open(&ctx));
        click(
            &ctx,
            &mut app,
            button.center(),
            egui::PointerButton::Primary,
        );
        assert!(egui::Popup::is_any_open(&ctx), "the sliders open");
        let popup = font_axes_popup_rect(&ctx, "propbar").expect("the sliders show");
        assert!(popup.top() >= button.bottom() - 1.0, "under the button");
        // A click on the weight slider sets the weight on the text, one
        // undo step, with the sliders still open.
        let history = app.engine.history_labels().0.len();
        let x = popup.right() - 100.0;
        let mut y = popup.top() + 4.0;
        while wght(&app).is_none() && y < popup.bottom() {
            click(
                &ctx,
                &mut app,
                egui::pos2(x, y),
                egui::PointerButton::Primary,
            );
            y += 4.0;
        }
        assert!(wght(&app).is_some(), "a click on the slider sets the axis");
        assert!(egui::Popup::is_any_open(&ctx), "the sliders stay open");
        assert_eq!(app.engine.history_labels().0.len(), history + 1);
        // A click outside closes them.
        click(
            &ctx,
            &mut app,
            egui::pos2(1500.0, 900.0),
            egui::PointerButton::Primary,
        );
        assert!(!egui::Popup::is_any_open(&ctx));
        // A static font: the button is there and opens nothing.
        app.select(vec![fixed]);
        frame(&ctx, &mut app);
        let button = font_axes_button_rect(&ctx, "propbar").expect("still on the bar");
        click(
            &ctx,
            &mut app,
            button.center(),
            egui::PointerButton::Primary,
        );
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "disabled for a static font"
        );
        // The Text docker has the same button beside its font size.
        app.select(vec![variable]);
        app.docker_tab = DockerTab::Text;
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(
            font_axes_button_rect(&ctx, "docker").is_some(),
            "in the Text docker"
        );
    }
}

#[cfg(test)]
mod title_tests {
    use super::titled_with_path;
    use std::path::Path;

    /// The window title names the drawing by its file's whole path and
    /// keeps what the tab adds to the name; a drawing with no file, or a
    /// tab title that is not the file's name, stays as it is (#1126).
    #[test]
    fn the_window_title_shows_the_files_whole_path() {
        let file = Path::new("/home/ana/work/poster.tdraw");
        assert_eq!(
            titled_with_path("poster", Some(file)),
            "/home/ana/work/poster.tdraw"
        );
        assert_eq!(
            titled_with_path("poster*", Some(file)),
            "/home/ana/work/poster.tdraw*"
        );
        assert_eq!(
            titled_with_path("poster:2*", Some(file)),
            "/home/ana/work/poster.tdraw:2*"
        );
        assert_eq!(titled_with_path("Untitled-1", None), "Untitled-1");
        assert_eq!(titled_with_path("Other", Some(file)), "Other");
    }
}
