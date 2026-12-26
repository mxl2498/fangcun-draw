#![allow(
    clippy::field_reassign_with_default,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::enum_variant_names,
    clippy::wrong_self_convention
)]
// The Android app starts from android.rs and does not use the desktop
// start-up (instance, gpu, startup_log, mcp ...), which is compiled all
// the same; the desktop and browser builds keep the warnings on.
#![cfg_attr(target_os = "android", allow(dead_code))]

//! TraceDraw app: a thin egui shell over the engine. The library holds
//! the whole app; `main.rs` is the desktop and browser program that calls
//! [`run`], and on Android the library is the app itself (`android.rs`,
//! loaded by the system as a shared library).

mod action_lines;
mod ai;
mod ai_candidates;
mod ai_image;
pub mod ai_image_result;
mod ai_photo;
mod ai_retry;
mod arrowhead_library;
mod ai_vectorize;
mod anchors;
#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod android_end;
#[cfg(test)]
mod android_package;
mod app;
pub mod assistant;
mod autocorrect;
mod barcode;
pub mod benchmark;
mod bg_remove;
mod bg_subject;
mod batch_output;
pub mod bitmap_entry;
mod bitmap_file;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod bitmap_copy;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod bitmap_return;
mod bitmap_fx;
mod bitmap_modes;
mod blend_link;
mod blend_tool;
mod border_grommet;
mod brushes;
mod balloons;
mod callouts;
mod captions;
mod chinese;
mod canvas;
mod clipboard;
mod clone_effect;
mod color_drop;
mod color_policy;
mod combine_files;
mod color_styles;
mod comments;
mod common_shapes;
mod connectors;
mod content_link;
mod contour_tool;
mod coords;
mod copy_effect;
mod copy_props;
mod corner_widgets;
mod corners;
mod crop_tool;
mod curve_join;
mod defaults;
mod describe;
#[cfg(test)]
mod devanagari_join_tests;
mod dictionary_download;
mod dimensions;
mod distort_tool;
mod doc_stats;
mod documents;
mod drag_chatter;
mod drawing_scale;
mod drop_files;
#[cfg(test)]
mod q06_canvas_tools_tests;
mod draw_inside;
mod line_profile;
mod magnific;
mod outline_presets;
mod canvas_fx;
mod rotate_lines;
mod grid_axis;
mod grid_geom;
mod grid_handles;
mod drag_copies;
mod drop_menu;
mod window_drop;
mod effect_line;
#[cfg(test)]
mod effect_line_tests;
mod effects_ui;
mod encode;
mod envelope_edit;
mod envelope_shapes;
pub mod exchange_manifest;
pub mod exchange_roundtrip;
mod export;
mod export_assets;
mod icc_embed;
mod quick_start;
mod quick_export;
mod connections;
mod extrude_tool;
mod eyedropper;
mod screen_sample;
mod file_hold;
mod file_presence;
mod files;
mod fill_page;
mod shape3d;
mod dialog_preview;
mod shape_gen;
mod shape_gen_bg;
mod shape_gen_cells;
mod shape_gen_curves;
mod shape_gen_fill;
mod shape_gen_growth;
mod shape_gen_knots;
mod shape_gen_pack;
mod shape_gen_rd;
mod shape_gen_slice;
mod shape_gen_tool;
mod shape_gen_warp;
mod fill_tool;
mod pattern_fill_tool;
mod sprayer_presets;
mod fit_live;
mod fit_path;
mod palette_gen;
mod path_pattern_app;
mod focus;
mod chart;
mod formula;
mod math_paste;
mod upscale_simple;
mod pins;
mod symbol_copies;
mod weave;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod font_folder;
mod font_install;
#[cfg(not(target_arch = "wasm32"))]
mod frame_stats;
#[cfg(not(target_arch = "wasm32"))]
mod hang_watch;
mod frame_gen;
mod frame_type;
mod fx;
mod gather_pages;
mod github;
#[cfg(not(target_arch = "wasm32"))]
mod gpu;
#[cfg(not(target_arch = "wasm32"))]
mod gpu_fx;
mod gradient_presets;
mod grammar;
mod guides;
mod help;
#[cfg(test)]
mod help_scene_list;
#[cfg(test)]
mod help_scenes;
#[cfg(test)]
mod help_shots;
mod hunspell;
mod i18n;
mod image_dpi;
mod insert_object;
mod embed_file;
mod import_place;
mod imposition;
mod imposition_fit;
mod typed_measure;
#[cfg(test)]
mod input_method_tests;
#[cfg(test)]
mod small_requests_tests;
#[cfg(test)]
mod requests_1211_tests;
#[cfg(test)]
mod requests_1214_tests;
#[cfg(test)]
mod stress_tests;
#[cfg(not(target_arch = "wasm32"))]
mod instance;
mod interaction;
mod interaction2;
mod join_tool;
mod freehand_reshape;
mod kind_nodes;
mod knife;
mod last_style;
mod lens;
mod live_fill_pick;
mod live_guides;
#[cfg(test)]
mod macos_package;
mod macro_convert;
mod macro_forms;
mod macros;
mod mcp;
mod external_panel;
#[cfg(not(target_arch = "wasm32"))]
mod mcp_link;
mod media;
mod mesh_tool;
mod color_points;
mod text_curve;
mod number_texts;
mod text_height;
mod blur_bar;
mod trace_sketch;
mod mixed;
mod math_expr;
mod math_shapes;
#[cfg(test)]
mod math_shapes_tests;
mod mockup;
mod mockup_photos;
#[cfg(test)]
mod mockup_gen_tests;
#[cfg(test)]
mod mockup_tests;
mod multipage;
mod my_shapes;
mod net;
mod new_document;
mod node_edit;
mod object_clone;
mod object_thumbs;
mod offset_shadow_handle;
mod ops;
mod ops2;
mod opening;
mod saving;
mod exporting;
mod package;
mod page_drop;
mod page_names;
mod painterly_tool;
mod palette;
mod palm;
mod parallel_lines;
mod pen;
mod pen_look;
mod perspective_draw;
mod pieces;
mod cut_tools;
#[cfg(test)]
mod pick_drag_tests;
mod picture_mosaic;
mod picture_plates;
mod pixel_actions;
mod pixel_adjust;
mod pixel_brush;
mod pixel_edit;
mod pixel_edit_app;
mod pixel_files;
mod pixel_fill;
mod pixel_history;
mod pixel_keep;
mod pixel_light;
mod pixel_liquify;
mod pixel_ops;
mod pixel_paint;
mod pixel_panels;
mod pixel_quad;
mod pixel_spray;
mod pixel_style;
mod pixel_surface;
mod pixel_text;
mod pixel_view;
mod pixel_warp;
mod placeholder;
mod plugins;
mod pmd_open;
mod preflight;
mod prefs;
mod print_layout;
mod print_merge;
#[cfg(all(unix, not(any(target_arch = "wasm32", target_os = "android"))))]
mod printer_query;
mod printers;
#[cfg(target_os = "windows")]
mod win_print;
mod qr;
mod qr_merge;
mod quick_commands;
mod raster;
mod recognize;
mod recovery;
mod resample;
mod script_debug;
mod script_filters;
mod scale_known;
mod table_shapes;
mod clip_copy;
mod effect_drag_preview;
mod scripting;
mod segment_delete;
mod select_region;
mod select_same;
mod underbase;
mod quick_cmds;
mod select_similar;
mod slices;
mod settings;
mod shadow_tool;
#[cfg(test)]
mod shadow_split_tests;
mod shape_builder;
mod shape_tool;
#[cfg(test)]
mod shaping_tests;
mod shelf;
mod shortcuts;
mod sizes;
mod snap;
mod snap_points;
mod soft_canvas;
mod soft_keyboard;
mod stuck_keys;
mod spell;
#[cfg(windows)]
mod spell_windows;
#[cfg(not(target_arch = "wasm32"))]
mod native_splash;
#[cfg(not(target_arch = "wasm32"))]
mod splash;
#[cfg(not(target_arch = "wasm32"))]
mod startup_log;
mod step_merge;
mod step_repeat;
mod storage_full;
mod straighten;
mod builtin_looks;
mod style_presets;
mod styles;
mod symbol_paste;
mod separation_view;
mod symmetry_edit;
mod system_chars;
mod system_locale;
mod system_prefs;
#[cfg(any(target_os = "macos", test))]
mod system_quit;
mod tab_ruler;
mod spreadsheet_editor;
mod spreadsheet_import;
mod table;
mod table_clipboard;
mod html_table;
mod table_external;
mod table_graphics;
mod master_pages;
mod page_batch;
mod table_parts;
mod table_templates;
mod table_tool;
mod templates;
mod text_editing;
#[cfg(test)]
mod text_effect_tests;
mod text_follow;
mod text_frames;
mod text_nodes;
mod text_path;
mod toc;
#[cfg(test)]
mod text_wrap_tests;
mod textflow;
mod theme;
mod thesaurus;
mod thumbnails;
mod time_tracker;
mod flow;
#[cfg(any(target_os = "linux", test))]
mod title_bar;
mod tools;
mod tools2;
mod touch_bars;
mod touch_modifiers;
mod touch_taps;
mod trace;
mod trace_blend;
#[cfg(test)]
mod trace_bench;
mod trace_fine;
mod trace_fit;
mod trace_fonts;
mod trace_job;
mod trace_native;
mod trace_preview;
mod trace_progress;
mod trace_shapes;
mod trace_smooth;
mod trace_strokes;
mod trace_text;
mod curves_to_text;
#[cfg(test)]
mod tiny_text_strips_tests;
#[cfg(test)]
mod quick_curves_tests;
mod tracecut;
mod tracecut_cut;
mod tracecut_make;
mod tracecut_nest;
mod tracecut_queue;
mod tracecut_send;
mod ui;
mod updates;
mod upscale;
#[cfg(not(target_arch = "wasm32"))]
mod upscale_net;
mod variable_outline;
mod symbol_brush;
mod symbol_scatter;
mod vector_mosaic;
mod view;
mod view_steps;
mod view_motion;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod wayland_copy;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(any(target_arch = "wasm32", test))]
mod web_page;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android", target_arch = "wasm32"))))]
mod portal_save;
#[cfg(windows)]
mod win_clipboard;
#[cfg(windows)]
mod win_file_open;
mod window_buttons;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod x11_clipboard;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod x11_copy;
// The pen pressure helper of the patched winit copy, with its tests
// (vendor/README.md), so that the gate runs them.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/pen_pressure.rs"]
mod winit_pen_pressure;
// The Linux touchpad pinch scale conversion in the same copy.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/pinch_scale.rs"]
mod winit_pinch_scale;
// The size bounds of the patched winit copy on Windows, with their tests
// (vendor/README.md, #2487).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/size_bounds.rs"]
mod winit_size_bounds;
// The pointer pixels and scale of the same copy on Linux (#2871).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/cursor_pixels.rs"]
mod winit_cursor_pixels;
// The pen pressure of the patched eframe's web layer, with its tests
// (vendor/README.md, #1410), so that the gate runs them.
#[cfg(test)]
#[path = "../../../vendor/eframe/src/web/pen_pressure.rs"]
mod eframe_web_pen_pressure;
// The input the patched eframe keeps while the window is minimized,
// with its tests (vendor/README.md, #3058).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/eframe/src/native/pending_input.rs"]
mod eframe_pending_input;
// The queue of files macOS asks to open, of the same copy (#646).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/opened_files.rs"]
mod winit_opened_files;
// The program's say on a quit of the application on macOS, of the same
// copy (#1669).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/quit_request.rs"]
mod winit_quit_request;
// Files dragged over a window on Wayland, of the same copy (#1142).
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[allow(dead_code)]
#[path = "../../../vendor/winit/src/file_drop.rs"]
mod winit_file_drop;
// Pictures dragged in from other programs, of the same copy (#2349): the
// mark of a dropped picture's file and the bitmap reading of the Windows
// clipboard, with its tests.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[allow(dead_code)]
#[path = "../../../vendor/winit/src/picture_drop.rs"]
pub(crate) mod winit_picture_drop;
// The pointer kept on a shortcut with Alt on Windows, of the same copy
// (#1922).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/alt_shortcuts.rs"]
mod winit_alt_shortcuts;
// A graphics tablet's pen on Wayland, of the same copy (#1841).
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[allow(dead_code)]
#[path = "../../../vendor/winit/src/tablet_tool.rs"]
mod winit_tablet_tool;
// A finger or a pen on the window's frame on Wayland, of the same copy
// (#2070).
#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[allow(dead_code)]
#[path = "../../../vendor/winit/src/frame_input.rs"]
mod winit_frame_input;
// A mouse's buttons, wheel and hover on Android, of the same copy
// (#2152, #2161).
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../../../vendor/winit/src/android_mouse.rs"]
mod winit_android_mouse;
mod workspace_file;

/// Stack of every thread TraceDraw starts without saying how large
/// (drawing, opening, saving, export workers), as the main window's
/// thread has (see build.rs): a drawing of a few hundred groups nested
/// in one another, which a file may hold, overflowed the 2 MB threads
/// get by default and ended the program. Only the part used is ever
/// taken from memory.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
const THREAD_STACK: &str = "8388608";

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn roomy_thread_stacks() {
    // Before any thread starts: the standard library reads it once.
    if std::env::var_os("RUST_MIN_STACK").is_none() {
        std::env::set_var("RUST_MIN_STACK", THREAD_STACK);
    }
}

/// Windows answers a look at an empty card reader or disc drive with a
/// "no disk" box of its own that can sit behind the window and leave
/// TraceDraw waiting on it (#4706); the look just fails instead.
#[cfg(windows)]
fn quiet_drive_errors() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX,
    };
    // SAFETY: SetErrorMode only sets this process's error mode flags.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX);
    }
}

#[cfg(not(any(windows, target_arch = "wasm32", target_os = "android")))]
fn quiet_drive_errors() {}

/// The desktop program: the window, with the command line's files and
/// options (see `docs/behavior/about-and-startup.md`).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn run() -> eframe::Result<()> {
    roomy_thread_stacks();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // One window for every start (#646): files given to a start while
    // TraceDraw runs go to its window, in tabs of their own, and this
    // start ends (before its log would replace the running one's).
    let files = instance::file_args(&args);
    let (inbox, handed_over) = std::sync::mpsc::channel();
    let mut primary = None;
    if instance::hands_over(&args) {
        let dir = settings::config_dir();
        let one_window = settings::one_window_only(dir.as_deref());
        match instance::claim_with(dir.as_deref(), &files, inbox.clone(), one_window) {
            instance::Claim::HandedOver => return Ok(()),
            instance::Claim::Primary(p) => primary = Some(p),
            instance::Claim::Alone => {}
        }
    }
    // The log in a file too and panics reported: the Windows build has no
    // console to show them (#570).
    startup_log::init();
    quiet_drive_errors();
    updates::clean_leftovers();
    tracedraw_text::install();
    tracedraw_io::emf::install();
    // `tracedraw --mcp`: no window, a Model Context Protocol server on
    // stdin/stdout (see mcp.rs and docs/behavior/mcp.md).
    if args.iter().any(|a| a == "--mcp") {
        mcp::serve();
        return Ok(());
    }
    // `tracedraw --mcp-window`: the same tools on the drawings of the open
    // window, which must let AI agents in (see mcp_link.rs).
    if args.iter().any(|a| a == "--mcp-window") {
        mcp_link::bridge();
        return Ok(());
    }
    // A step that takes long is noted in a file; a crash is offered.
    hang_watch::start();
    // `tracedraw --x11`: the window opens through X11 (XWayland on a
    // Wayland desktop), where a graphics tablet's pen moves the pointer
    // (#850). The patched windowing layer reads a pen on Wayland too
    // since #1841, so this is for compositors without the tablet
    // protocol (see docs/behavior/pen-pressure.md).
    // Without an X server there is no window to open: say so and stop,
    // rather than let every renderer fail in turn.
    #[cfg(target_os = "linux")]
    let x11_asked = args.iter().any(|a| a == "--x11");
    #[cfg(target_os = "linux")]
    if x11_asked && !title_bar::env_set("DISPLAY") {
        // The log writes to stderr as well as to its file.
        log::error!(
            "tracedraw --x11: DISPLAY is not set, so there is no X server to open the window \
             on. --x11 needs XWayland (on a Wayland desktop) or an X11 session; start \
             TraceDraw without --x11 to use Wayland."
        );
        std::process::exit(2);
    }
    // The system font list is read while the window and the graphics
    // driver start up, not after them: the editor needs it (the font
    // lists, the text in drawings). The window never waits for it on its
    // own thread: the splash screen (or a plain window) is drawn until it
    // is in (#1388).
    tracedraw_text::load_in_background();
    // `--no-splash` or TRACEDRAW_NO_SPLASH (automation, the visual
    // checks): straight into a plain window at the default size.
    let plain = args.iter().any(|a| a == "--no-splash")
        || std::env::var("TRACEDRAW_NO_SPLASH").is_ok_and(|v| !v.is_empty() && v != "0");
    // The first file opens as the window starts, the others after it.
    let mut files = files.into_iter();
    let open_path = files.next();
    let rest: Vec<std::path::PathBuf> = files.collect();
    if !rest.is_empty() {
        let _ = inbox.send(rest);
    }
    let wake = primary.as_ref().map(|p| p.wake.clone());
    // macOS sends the files opened from Finder (double click, Open With,
    // the Dock icon) as an "open documents" event, at launch and while
    // TraceDraw runs, never on the command line (#646): they join the
    // files handed over and open in tabs of this window.
    #[cfg(target_os = "macos")]
    let wake = {
        let wake = wake.unwrap_or_default();
        let (sink, ctx) = (inbox.clone(), wake.clone());
        winit::platform::macos::set_open_files_handler(move |files| {
            instance::deliver_opened(&sink, ctx.get(), files);
        });
        // Command+Q, the application menu's and the Dock's Quit, a
        // log-out: with unsaved drawings TraceDraw takes the quit over
        // and asks about each, as File > Exit does (#1669).
        let ctx = wake.clone();
        winit::platform::macos::set_quit_handler(move || {
            system_quit::SYSTEM_QUIT.system_asks(ctx.get())
        });
        Some(wake)
    };
    let mut settings = settings::Settings::load();
    // `--reset-settings`: every preference back to how TraceDraw comes
    // (the recent drawings and the window's size are kept).
    if args.iter().any(|a| a == "--reset-settings") {
        settings = settings.reset_keeping_history();
        settings.save();
    }
    // The language picked in Options, else the installer's, else the
    // system's (docs/behavior/language.md).
    i18n::set_language(i18n::startup_language_here(&settings.language));
    // Options > General > "Use the desktop's title bar": through XWayland
    // when the Wayland compositor draws no title bars (#2070), on by
    // default so that file drops arrive there (#2486). `--wayland` keeps
    // the native Wayland window for one start.
    #[cfg(target_os = "linux")]
    let wayland_asked = args.iter().any(|a| a == "--wayland");
    #[cfg(target_os = "linux")]
    let x11 = x11_asked
        || title_bar::through_x11(
            settings.system_title_bar && !wayland_asked,
            title_bar::env_set("WAYLAND_DISPLAY"),
            title_bar::env_set("DISPLAY"),
            title_bar::compositor_offers_title_bars,
        );
    #[cfg(target_os = "linux")]
    if x11 && !x11_asked {
        log::info!("opening the window through X11 for the desktop's title bar");
    }
    let splash = settings.show_splash && !plain;
    let splash_seconds = f64::from(settings.splash_seconds);
    let viewport = if splash {
        // The splash has no frame, so it cannot be dragged larger; it is
        // still created resizable: some window managers (Xfwm4) keep a
        // window made not resizable at its size for good, and the main
        // window it becomes could then neither be resized nor maximized.
        egui::ViewportBuilder::default()
            .with_inner_size(splash::SIZE)
            .with_decorations(false)
            .with_resizable(true)
            .with_title("方寸 Draw")
            .with_app_id(splash::APP_ID)
            .with_icon(splash::window_icon())
            // In front of the windows already open (#4584).
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
    } else {
        splash::main_window_builder(&settings, plain)
    };
    // The graphics card, or its software adapter with hardware
    // acceleration off; `--renderer=` when a start before could not open
    // the window (#445, #439).
    // A start before that never showed a frame (the driver crashed or
    // hung it, before the window was made or while it drew the first
    // frame) goes on with the next renderer (#570, #1999).
    let last_failed = gpu::failed_attempt();
    if let Some(f) = last_failed {
        log::warn!("the last start did not show the window with {f:?}");
    }
    let failed = gpu::Mode::from_args(&args)
        .is_none()
        .then_some(last_failed)
        .flatten();
    // The splash drawn by the system, at once and without the graphics
    // card, while the renderer is set up (#4321): the other splash is
    // drawn by that renderer, so nothing showed while it was tried.
    let retrying = native_splash::retrying(failed.is_some());
    if native_splash::wanted(plain, settings.show_splash, retrying) {
        native_splash::show(if retrying {
            native_splash::Status::TryingAnother
        } else {
            native_splash::Status::SettingUp
        });
    }
    let mode = gpu::Mode::for_start(&args, &settings, failed);
    let first = gpu::Mode::first(&settings);
    let next = mode.next(first);
    gpu::note_next(next);
    // Said in the status bar once a frame is shown (#1999).
    gpu::note_fallback(gpu::fell_back(mode, first, last_failed));
    log::info!("opening the window with {mode:?} (Options asks for {first:?})");
    gpu::begin_attempt(mode);
    // A renderer that hangs never returns here to hand over (#570).
    gpu::watch_start(
        mode,
        next,
        args.clone(),
        primary.as_ref().map(|p| p.decline.clone()),
    );
    let (renderer, wgpu_options) = gpu::options(mode, &settings.gpu_adapter);
    let options = eframe::NativeOptions {
        viewport,
        centered: splash,
        renderer,
        wgpu_options,
        // Characters keyboard programs send that the windowing layer
        // would lose (#1151).
        #[cfg(windows)]
        event_loop_builder: Some(Box::new(system_chars::install)),
        // `--x11`: the window through X11, chosen from the windowing
        // layer, so the environment children inherit stays as it was.
        #[cfg(target_os = "linux")]
        event_loop_builder: x11.then(|| -> eframe::EventLoopBuilderHook {
            Box::new(|builder| {
                use winit::platform::x11::EventLoopBuilderExtX11 as _;
                builder.with_x11();
            })
        }),
        ..Default::default()
    };
    // A panic before the window opens is this renderer failing (eframe's
    // OpenGL set-up panics when the driver offers no matching format):
    // caught, so the next renderer is still tried (#616).
    startup_log::quiet_panics(next.is_some());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(
            "方寸 Draw",
            options,
            Box::new(move |cc| {
                gpu::note_renderer(cc, mode);
                // A paste shortcut reads the clipboard's text only when it
                // offers text (#1488).
                eframe::set_paste_text_gate(clipboard::paste_may_read_text);
                system_chars::set_context(&cc.egui_ctx);
                if let Some(w) = &wake {
                    let _ = w.set(cc.egui_ctx.clone());
                }
                let mut shell = if splash {
                    Shell::with_splash(cc, open_path, splash_seconds)
                } else {
                    Shell::new(cc, open_path)
                };
                shell.handed_over = Some(instance::Inbox::new(handed_over));
                Ok(Box::new(shell))
            }),
        )
    }));
    startup_log::quiet_panics(false);
    // A panic of the last renderer was reported as a crash already.
    let reported = result.is_err() && next.is_none();
    let result = match result {
        Ok(r) => r,
        Err(panic) if gpu::window_opened() => std::panic::resume_unwind(panic),
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(eframe::Error::AppCreation(what.into()))
        }
    };
    // A start with the next renderer must be able to take the place.
    drop(primary);
    let Err(e) = result else {
        // The window opened but what the renderer drew came back nearly
        // black (#616): the next renderer, in a new start.
        if let (true, Some(next)) = (gpu::blind(), next) {
            log::warn!(
                "the window opened with {mode:?} but its frames came back nearly black; trying {next:?}"
            );
            if !gpu::restart_with(next, &args, true) {
                let what = format!(
                    "the window opened with {mode:?} but what it drew came back nearly black, and TraceDraw could not start again with {next:?}"
                );
                log::error!("{what}");
                startup_log::no_window(&what);
            }
        } else if let Some(next) = gpu::take_restart_after_exit() {
            // Help > Benchmark: with or without the graphics card.
            log::info!("starting again with {next:?} for the benchmark");
            if !gpu::restart_with(next, &args, false) {
                log::error!("TraceDraw could not start again with {next:?}");
            }
        }
        return Ok(());
    };
    // The window could not be opened this way: the next renderer, in a
    // new start (a window system cannot be set up twice in one).
    if let Some(next) = next {
        log::warn!("the window did not open with {mode:?} ({e}); trying {next:?}");
        if gpu::restart_with(next, &args, true) {
            return Ok(());
        }
    }
    log::error!("the window could not be opened with {mode:?}: {e}");
    if !reported {
        startup_log::no_window(&e.to_string());
    }
    Err(e)
}

/// The browser build starts from `web::start` (the page loads the module,
/// which runs the program's `main`, which calls this).
#[cfg(target_arch = "wasm32")]
pub fn run() {
    web::start();
}

struct Shell {
    app: Option<app::App>,
    /// The splash screen while TraceDraw starts (see splash.rs).
    #[cfg(not(target_arch = "wasm32"))]
    splash: Option<splash::Splash>,
    /// The file to open once the splash is done.
    #[cfg(not(target_arch = "wasm32"))]
    open: Option<std::path::PathBuf>,
    /// Files later starts handed over (see instance.rs).
    #[cfg(not(target_arch = "wasm32"))]
    handed_over: Option<instance::Inbox>,
    /// Frames paced on a software adapter (#616).
    #[cfg(not(target_arch = "wasm32"))]
    pacer: gpu::Pacer,
    /// The main window settling after it opens (see
    /// `splash::WindowSettle`).
    #[cfg(not(target_arch = "wasm32"))]
    window_settle: splash::WindowSettle,
    /// The splash window growing into the main window: drawn plain until
    /// it has its size (see `splash::WindowGrow`, #1673).
    #[cfg(not(target_arch = "wasm32"))]
    window_grow: Option<splash::WindowGrow>,
    /// Where the check of the OpenGL renderer stands (see
    /// `check_renderer`).
    #[cfg(not(target_arch = "wasm32"))]
    renderer_check: RendererCheck,
    /// How many read-backs came back nearly black with the window in
    /// front.
    #[cfg(not(target_arch = "wasm32"))]
    blind_reads: u8,
    /// The main-window frames the check has seen (`window_frames` stops
    /// counting at `splash::SETTLE_FRAMES`).
    #[cfg(not(target_arch = "wasm32"))]
    check_frames: u32,
    /// The interface fonts still being read; the window draws with the
    /// bundled ones until they are in.
    #[cfg(not(target_arch = "wasm32"))]
    fonts: theme::FontLoad,
    /// Without the splash screen: the editor, with the file it opens,
    /// waits for the system font list, which it cannot be built without;
    /// the window is drawn plain meanwhile, never held (#1388).
    #[cfg(not(target_arch = "wasm32"))]
    deferred: Option<Option<std::path::PathBuf>>,
}

/// Where the check of the OpenGL renderer stands (`Shell::check_renderer`).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RendererCheck {
    /// A read-back is asked for at this main-window frame.
    At(u32),
    /// Asked for: the probe is drawn until the picture arrives.
    Pending,
    /// Over: the window is drawn, or blind and closing, or nothing is
    /// left to try.
    Done,
}

impl Shell {
    /// The editor at once (the browser build, or no splash screen); on
    /// the desktop as soon as the system font list is in (see
    /// `deferred`).
    fn new(cc: &eframe::CreationContext<'_>, open: Option<std::path::PathBuf>) -> Self {
        // The system's text size and contrast, followed from now on (#1412).
        system_prefs::watch(&cc.egui_ctx);
        #[cfg(target_arch = "wasm32")]
        theme::install_fonts(&cc.egui_ctx);
        // Old Type 1 fonts converted once and kept, not at every start
        // (#4025).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = settings::config_dir() {
            tracedraw_text::type1::set_cache_dir(dir.join("font-cache"));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let wait = !tracedraw_text::fonts_loaded() && tracedraw_text::load_in_background();
        #[cfg(not(target_arch = "wasm32"))]
        let fonts = if wait {
            // The bundled fonts now, the full ones once read.
            cc.egui_ctx.set_fonts(theme::bundled_font_definitions());
            cc.egui_ctx.set_visuals(theme::visuals());
            theme::FontLoad::start()
        } else {
            theme::install_fonts_in_background(&cc.egui_ctx)
        };
        #[cfg(not(target_arch = "wasm32"))]
        let (app, deferred) = if wait {
            log::info!("the editor waits for the system font list");
            (None, Some(open))
        } else {
            (Some(app::App::new(&cc.egui_ctx, open)), None)
        };
        #[cfg(target_arch = "wasm32")]
        let app = Some(app::App::new(&cc.egui_ctx, open));
        Shell {
            app,
            #[cfg(not(target_arch = "wasm32"))]
            splash: None,
            #[cfg(not(target_arch = "wasm32"))]
            open: None,
            #[cfg(not(target_arch = "wasm32"))]
            handed_over: None,
            #[cfg(not(target_arch = "wasm32"))]
            pacer: gpu::Pacer::new(cc),
            #[cfg(not(target_arch = "wasm32"))]
            window_settle: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            window_grow: None,
            #[cfg(not(target_arch = "wasm32"))]
            renderer_check: RendererCheck::At(gpu::CHECKED_FRAME),
            #[cfg(not(target_arch = "wasm32"))]
            blind_reads: 0,
            #[cfg(not(target_arch = "wasm32"))]
            check_frames: 0,
            #[cfg(not(target_arch = "wasm32"))]
            fonts,
            #[cfg(not(target_arch = "wasm32"))]
            deferred,
        }
    }

    /// The splash screen first; the editor is built when it is done.
    #[cfg(not(target_arch = "wasm32"))]
    fn with_splash(
        cc: &eframe::CreationContext<'_>,
        open: Option<std::path::PathBuf>,
        least_seconds: f64,
    ) -> Self {
        Shell {
            app: None,
            splash: Some(
                splash::Splash::start(&cc.egui_ctx, open.as_deref()).at_least(least_seconds),
            ),
            open,
            handed_over: None,
            pacer: gpu::Pacer::new(cc),
            window_settle: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            window_grow: None,
            renderer_check: RendererCheck::At(gpu::CHECKED_FRAME),
            blind_reads: 0,
            check_frames: 0,
            fonts: theme::FontLoad::default(),
            deferred: None,
        }
    }

    /// Without the splash screen: build the editor once the system font
    /// list (and, for a language that needs one, the system font of its
    /// script) is in; until then draw the plain window and look again a
    /// little later. True while the editor is still waited for.
    #[cfg(not(target_arch = "wasm32"))]
    fn build_deferred(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(open) = self.deferred.as_mut() else {
            return false;
        };
        let script = theme::needs_system_font(&i18n::language());
        if !editor_can_start(tracedraw_text::fonts_loaded(), script, &self.fonts) {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
            return true;
        }
        let open = open.take();
        self.deferred = None;
        if script {
            ui.ctx().set_fonts(self.fonts.finish());
        }
        self.app = Some(app::App::new(ui.ctx(), open));
        ui.ctx().request_repaint();
        false
    }

    /// The OpenGL renderer is checked once it draws: a frame of the main
    /// window is read back and looked at, with a probe drawn last in it
    /// (`gpu::renderer_blind`). A driver that takes every call and shows
    /// nothing (#616: the first meshes of a frame right, the rest black)
    /// loses the probe and leaves the frame nearly black; after
    /// `gpu::BLIND_READS` such read-backs with the window in front the
    /// renderer is noted as blind and the window closes, so the start
    /// goes on with the next renderer. The first read-back is asked for
    /// at frame `gpu::CHECKED_FRAME` and is of the frame after it; a
    /// read-back of a window another covers does not count, and when no
    /// renderer is left to try the window stays.
    #[cfg(not(target_arch = "wasm32"))]
    fn check_renderer(&mut self, ctx: &egui::Context) {
        if gpu::mode_in_use() != Some(gpu::Mode::Gl) {
            return;
        }
        let frame = self.check_frames;
        self.check_frames += 1;
        if frame == 0 && gpu::gl_drawn_before() {
            // Read back drawn by an earlier start on this computer: a dark
            // first frame now is a drawing still loading, not the driver
            // (#4236).
            self.renderer_check = RendererCheck::Done;
            return;
        }
        match self.renderer_check {
            RendererCheck::Done => return,
            RendererCheck::At(at) => {
                if frame >= at {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                        RENDERER_CHECK,
                    )));
                    ctx.request_repaint();
                    self.renderer_check = RendererCheck::Pending;
                    paint_probe(ctx);
                } else if ctx.input(|i| i.viewport().focused) != Some(false) {
                    // The frames up to it keep coming while the window is
                    // in front; a window behind another waits for an event.
                    ctx.request_repaint();
                }
                return;
            }
            RendererCheck::Pending => {}
        }
        let probe = paint_probe(ctx);
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot {
                    user_data, image, ..
                } if user_data
                    .data
                    .as_ref()
                    .and_then(|d| d.downcast_ref::<&str>())
                    .is_some_and(|tag| *tag == RENDERER_CHECK) =>
                {
                    Some(image.clone())
                }
                _ => None,
            })
        });
        let Some(image) = image else {
            return;
        };
        let [w, h] = image.size;
        if !gpu::renderer_blind(&image, probe) {
            self.renderer_check = RendererCheck::Done;
            log::info!("the window ({w} x {h} px) read back drawn");
            gpu::note_gl_drawn();
            return;
        }
        if ctx.input(|i| i.viewport().focused) == Some(false) {
            log::warn!(
                "the window ({w} x {h} px) came back nearly black from the renderer while another window is in front; checking again"
            );
        } else {
            self.blind_reads += 1;
            log::error!(
                "the window ({w} x {h} px) came back nearly black from the renderer: it draws nothing that can be seen ({} of {})",
                self.blind_reads,
                gpu::BLIND_READS
            );
        }
        if self.blind_reads < gpu::BLIND_READS {
            self.renderer_check = RendererCheck::At(frame + gpu::RECHECK_FRAMES);
            ctx.request_repaint();
            return;
        }
        self.renderer_check = RendererCheck::Done;
        if gpu::next_renderer().is_none() {
            log::error!("no other renderer is left to try; the window stays");
            return;
        }
        gpu::note_blind();
        // The window closes whatever the documents hold: nothing of them
        // can be seen, and the start goes on with them.
        if let Some(app) = self.app.as_mut() {
            app.quit_now = true;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// Whether the editor can be built without waiting on the window's
/// thread: the system font list is in (`fonts_loaded`), and when the
/// interface language needs a system font for its `script`, the
/// interface fonts are read too (#1388).
#[cfg(not(target_arch = "wasm32"))]
fn editor_can_start(fonts_loaded: bool, script: bool, ui_fonts: &theme::FontLoad) -> bool {
    fonts_loaded && (!script || ui_fonts.is_finished())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod start_tests {
    use super::*;

    /// Without the splash screen the editor is built only once the
    /// system font list is in, and for a language that needs a system
    /// font once the interface fonts are read too; until then the window
    /// is drawn plain instead of waiting on its thread (#1388).
    #[test]
    fn the_editor_starts_once_the_fonts_are_in() {
        let done = theme::FontLoad::default();
        assert!(done.is_finished());
        assert!(!editor_can_start(false, false, &done));
        assert!(!editor_can_start(false, true, &done));
        assert!(editor_can_start(true, false, &done));
        assert!(editor_can_start(true, true, &done));
        // Interface fonts still being read hold back only a language that
        // needs them.
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let pending = theme::FontLoad::from_thread(std::thread::spawn(move || {
            let _ = rx.recv();
            egui::FontDefinitions::default()
        }));
        assert!(editor_can_start(true, false, &pending));
        assert!(!editor_can_start(true, true, &pending));
        let _ = tx.send(());
    }
}

/// Draw the probe of `Shell::check_renderer`, a light square
/// `gpu::PROBE_SIDE` points wide near the window's bottom right corner,
/// on the topmost layer, so that it is the last mesh of the frame; the
/// pixel its centre lands on is returned.
#[cfg(not(target_arch = "wasm32"))]
fn paint_probe(ctx: &egui::Context) -> [usize; 2] {
    let window = ctx.content_rect();
    let side = gpu::PROBE_SIDE;
    let probe = egui::Rect::from_min_size(
        egui::pos2(window.max.x - 2.0 * side, window.max.y - 2.0 * side),
        egui::vec2(side, side),
    );
    ctx.debug_painter()
        .rect_filled(probe, 0.0, egui::Color32::from_gray(220));
    let pixels_per_point = ctx.pixels_per_point();
    let px = |points: f32| (points * pixels_per_point).round().max(0.0) as usize;
    [px(probe.center().x), px(probe.center().y)]
}

/// The tag of the frame read back by `Shell::check_renderer`.
#[cfg(not(target_arch = "wasm32"))]
const RENDERER_CHECK: &str = "renderer-check";

/// The end of a step of the frame, named for the slow-frame log
/// (`frame_stats::mark`, d#2729).
#[inline]
pub(crate) fn frame_mark(name: &'static str) {
    #[cfg(not(target_arch = "wasm32"))]
    frame_stats::mark(name);
    #[cfg(target_arch = "wasm32")]
    let _ = name;
}

#[cfg(not(target_arch = "wasm32"))]
impl Shell {
    /// The window's graphics card was lost (#5610): nothing more can be
    /// drawn in this run. The settings are written, the drawings with
    /// unsaved changes are backed up as when the system quits the
    /// program without asking, and TraceDraw starts again, where it
    /// offers them.
    fn leave_after_card_lost(&mut self) {
        external_panel::release();
        if let Some(app) = self.app.as_mut() {
            app.wait_for_saving();
            app.wait_for_exporting();
            app.save_settings();
            app.leave_session();
        }
        if !gpu::start_again_after_card_lost() {
            let what = "the graphics card stopped answering and TraceDraw could not start again; drawings with unsaved changes were backed up and are offered at the next start";
            log::error!("{what}");
            startup_log::no_window(what);
        }
        std::process::exit(0);
    }
}

impl eframe::App for Shell {
    /// Characters the windowing layer lost (input methods on Windows,
    /// #1151) and what Android's on-screen keyboard typed (#1309) join the
    /// frame's input. A graphics tablet's
    /// pressure is read from the touch events, and the pen's touches that
    /// only move are taken out, so egui never takes the pen for a touch
    /// screen (#850, see `pen.rs`).
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        system_chars::take_into(raw_input);
        // What Android's on-screen keyboard typed (#1309).
        soft_keyboard::take_into(raw_input);
        // Shift left down by an on-screen keyboard once typing ends (#6742).
        stuck_keys::filter_raw_input(ctx, raw_input);
        pen::filter_raw_input(ctx, raw_input);
        // A pen that lifts for an instant, or a press reported twice,
        // keeps one drag one drag (#5353).
        drag_chatter::DragChatter::filter_raw_input(ctx, raw_input);
        // A text box's right-click menu picked last frame (#3798).
        ui::text_field_menu::raw_input(raw_input);
        interaction::release_chorded_left(ctx, raw_input);
        // Shift+Delete and Ctrl+Insert cut and copy off Windows too (#6306).
        interaction::clipboard_keys(raw_input, cfg!(target_os = "windows"));
        // While a large drawing is written off the interface's thread
        // nothing typed, clicked or dropped reaches it (#4011).
        if self
            .app
            .as_ref()
            .is_some_and(|app| app.saving.is_some() || app.exporting.is_some())
        {
            saving::hold_input(raw_input);
        }
        // The screen's safe area on Android (#1917).
        if let Some(app) = self.app.as_ref() {
            ui::screen_margins::apply(ctx, &app.settings, raw_input);
        }
        // Shift, Ctrl and Alt held from the keys on the drawing by a
        // finger, tapped (#1499) or held down while another finger draws
        // (#2362).
        if let Some(app) = self.app.as_mut() {
            touch_modifiers::fingers_on_keys(app, raw_input);
            touch_bars::second_finger_copies(app, raw_input);
            app.touch_mods.apply(ctx, raw_input);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(not(target_arch = "wasm32"))]
        if gpu::card_lost() {
            self.leave_after_card_lost();
        }
        // Files a later start handed over bring the window up, minimized
        // too: a minimized window runs this and no ui (#2129).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(inbox) = &mut self.handed_over {
            if instance::bring_up_for_handed_over(ctx, inbox) {
                ctx.request_repaint();
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // A frame stuck for long is a hang, reported (hang_watch.rs).
        #[cfg(not(target_arch = "wasm32"))]
        let _hang_frame = hang_watch::Frame::begin();
        // The start works once a frame reached the screen, not when the
        // window was made (#1999).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(mode) = gpu::mode_in_use() {
            gpu::note_frame(ui.ctx(), mode);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.pacer.pace();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(splash) = self.splash.as_mut() {
            if splash.update(ui) == splash::Step::Wait {
                return;
            }
            let reset = splash.reset_requested;
            // Fonts not read yet are installed once they are.
            self.fonts = splash.take_fonts();
            self.splash = None;
            let built = web_time::Instant::now();
            let mut app = app::App::new(ui.ctx(), self.open.take());
            log::info!(
                "the editor was built in {:.0} ms",
                built.elapsed().as_secs_f64() * 1000.0
            );
            // This frame shows plain, not the splash: the window system
            // may grow the window before the next frame is drawn, and the
            // last splash frame stayed in its corner meanwhile (#1673).
            let fill = ui.ctx().global_style().visuals.panel_fill;
            ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
            self.window_grow = Some(splash::open_main_window(ui.ctx(), &app.settings));
            // F8 held while TraceDraw started: ask before resetting.
            if reset {
                app.dialog = ui::dialogs::Dialog::ConfirmResetSettings;
            }
            self.app = Some(app);
            ui.ctx().request_repaint();
            return;
        }
        // The window growing from the splash's size: drawn plain, the
        // editor's first frame waits for the window's own size (#1673).
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(grow), Some(app)) = (self.window_grow.as_mut(), self.app.as_ref()) {
            if !grow.step(ui) {
                // A window that starts maximized is maximized meanwhile.
                if self.window_settle.settling() {
                    self.window_settle.step(ui.ctx(), &app.settings);
                }
                return;
            }
            self.window_grow = None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.build_deferred(ui) {
            return;
        }
        if self.app.is_none() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.check_renderer(ui.ctx());
        let Some(app) = self.app.as_mut() else {
            return;
        };
        // The first frame's window size, and frame statistics at debug
        // level (#616).
        #[cfg(not(target_arch = "wasm32"))]
        let began = frame_stats::begin(ui.ctx());
        // The system fonts of the interface, read while the editor came up.
        #[cfg(not(target_arch = "wasm32"))]
        if self.fonts.poll(ui.ctx()) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Spelling dictionaries being downloaded (#1405).
        dictionary_download::fetch_kept(&app.settings.spelling.downloaded_dictionaries);
        for finished in dictionary_download::poll() {
            app.status = dictionary_download::status(&finished);
        }
        // Fonts text asked for (browser build), and fonts that arrived.
        #[cfg(target_arch = "wasm32")]
        web::sync_ui_fonts(ui.ctx());
        #[cfg(target_arch = "wasm32")]
        web::fetch_requested_fonts();
        // Fonts the browser kept from earlier visits (#1400).
        #[cfg(target_arch = "wasm32")]
        ui::font_manager::take_stored_fonts(app);
        app.sync_fonts();
        // What the browser could not keep (#1414).
        app.tell_storage_refusals();
        app.sync_document_colors();
        // File dialogs that finished in the background.
        files::run_finished(app, ui.ctx());
        // Clipboard pictures are read and encoded away from the UI thread.
        app.poll_clipboard_paste();
        app.poll_text_paste_read();
        // A paste shortcut next frame goes to a field or a table cell,
        // which take the text read with the key; else the paste reads the
        // clipboard off this thread (#4636).
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        clipboard::note_paste_reads_text_now(
            ui.ctx().egui_wants_keyboard_input()
                || (app.table_edit.is_some()
                    && matches!(app.tool, crate::tools::Tool::Table | crate::tools::Tool::Text)),
        );
        // Files a later start handed over (one try_recv when none came).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(inbox) = &mut self.handed_over {
            if instance::take_handed_over(app, ui.ctx(), inbox) {
                ui.ctx().request_repaint();
            }
        }
        // Files picked together in File > Open, each once the question
        // the one before asked is answered (#4954).
        if !app.open_queue.is_empty() && app.open_next_queued() {
            ui.ctx().request_repaint();
        }
        // Files the system opened with the installed browser app (#646).
        #[cfg(target_arch = "wasm32")]
        if !app.closing_all && matches!(app.dialog, crate::ui::dialogs::Dialog::None) {
            for path in web::take_launched_files() {
                app.open_path(path);
            }
        }
        // Requests of AI agents for the open drawing (MCP).
        #[cfg(not(target_arch = "wasm32"))]
        if app.sync_mcp_link(ui.ctx()) {
            ui.ctx().request_repaint();
        }
        // Equations pasted from an equation editor (#5573): the clipboard
        // code reads the option off the interface's thread.
        crate::math_paste::set_enabled(app.settings.paste_equations);
        // Fonts installed with the program open, read again when the
        // window gets the focus back (#5550, an option).
        if app.settings.watch_fonts {
            let focused = ui.ctx().input(|i| i.viewport().focused.unwrap_or(true));
            if app.watch_installed_fonts(focused) {
                ui.ctx().request_repaint();
            }
        }
        // Fonts being installed off the interface's thread (d#3200).
        if app.poll_font_installs() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // A large drawing being saved off the interface's thread (#4011):
        // a window closed meanwhile waits for the file.
        if (app.saving.is_some() || app.exporting.is_some())
            && ui.ctx().input(|i| i.viewport().close_requested())
        {
            app.wait_for_saving();
            app.wait_for_exporting();
        }
        if app.poll_saving() | app.poll_exporting() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // A large file of another format about to be opened: its notice
        // is on screen before the reading starts.
        if app.poll_open_notice() {
            ui.ctx().request_repaint();
        }
        // A large drawing being opened off the interface's thread (#2849).
        if app.poll_opening() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // An answer from GitHub (File > GitHub).
        if app.poll_github() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // A reply of the AI service (AI Drawing).
        if app.poll_ai() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Pictures from the image service (AI Generate).
        if app.poll_ai_image() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // A larger picture from Magnific (#5516).
        if app.poll_magnific() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        // Curves from the vectorization service (Vectorize with AI).
        if app.poll_ai_vectorize() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // A Picture Mosaic library indexed on worker threads.
        if app.poll_picture_mosaic_index() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // What the program does, for a report of a hang, and a report of
        // a hang or a crash offered.
        #[cfg(not(target_arch = "wasm32"))]
        hang_watch::poll(app);
        frame_mark("before the interface");
        // File dialogs opened in this frame belong to the main window
        // (#5539).
        files::set_dialog_parent(_frame);
        ui::root(app, ui);
        // Another program's window docked as a panel follows it.
        external_panel::sync(app, ui.ctx(), _frame);
        ui::text_field_menu::show(ui.ctx());
        // Keyboard handling captures a browser paste's target before its
        // files are applied, even if their promise finished before this frame.
        app.take_handed_pastes();
        frame_mark("the dialogs");
        // The frame around the safe area (#1917).
        ui::screen_margins::paint(ui.ctx(), &app.settings);
        // The emulator check's typing test (Android, soft_keyboard.rs).
        #[cfg(target_os = "android")]
        soft_keyboard::check::frame(app);
        // Dimensions moved or scaled this frame show their new values.
        app.bake_dimensions();
        // Bitmap effects on vector objects follow what changed them.
        app.sync_raster_fx();
        // Connectors follow the objects they join.
        app.refresh_connectors();
        // Callouts follow their text.
        app.refresh_callouts();
        // Live area objects follow their outlines (#5435).
        app.refresh_live_areas();
        // The text fields show the text at the caret of a table cell.
        app.sync_text_bar_from_cell();
        // Blends follow their end objects.
        app.refresh_blends();
        // Live fits follow their paths and objects.
        app.refresh_live_fits();
        // Patterns along paths follow their pattern objects (#4586).
        app.refresh_path_patterns();
        // Texts set to follow their paths are fitted again (#3571).
        app.refresh_text_follow();
        // Objects of the facing page selected with the current page's go
        // back to their page once deselected (#3817).
        app.return_spread_adopted();
        // The window's state is kept once it has settled; until then it
        // is maximized when it should start so, and checked (#787).
        #[cfg(not(target_arch = "wasm32"))]
        if self.window_settle.settling() {
            self.window_settle.step(ui.ctx(), &app.settings);
        } else {
            splash::remember_window(ui.ctx(), &mut app.settings);
        }
        // Preferences changed this frame last without waiting for the
        // exit (the browser has none).
        app.autosave_settings(Some(ui.ctx()));
        // Bitmaps edited outside follow their files.
        app.watch_linked_bitmaps(Some(ui.ctx()), web_time::Instant::now());
        if app.clipboard_paste_busy() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Progress);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
        // A pointer left hidden shows as a blank image on Windows, where
        // hiding it waits for the mouse to move (#1124).
        ui::cursors::finish_frame(ui.ctx());
        #[cfg(not(target_arch = "wasm32"))]
        frame_stats::end(ui.ctx(), began);
    }

    /// Back up the drawings with unsaved changes at once (#1395). eframe
    /// calls this when the Android app goes to the background (its window
    /// goes, and the system may end the process there without another
    /// word), when the program closes, and in a browser when the page
    /// loses the focus, is hidden or is about to be left: a page about to
    /// be left backs up while the browser asks, a hidden one (another
    /// tab, a minimized window, a phone's home screen, a tab being
    /// closed) because it may be discarded with no other event, and a
    /// page left for good ends its session as a closing program does.
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        let Some(app) = self.app.as_mut() else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            if web::backups::left() {
                app.leave_session();
                return;
            }
            // Both asked: the flag is cleared either way.
            let unloading = web::backups::take_unloading();
            if !(unloading || web::backups::page_hidden()) {
                return;
            }
        }
        app.backup_now();
    }

    /// No saves on a timer: `save` is for the moments above only, and
    /// the auto-backup keeps its own minutes.
    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::MAX
    }

    /// Keep the toolbox, dockers and other preferences for the next
    /// session; drawings left unsaved stay backed up for it.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A docked window goes back to its program before ours closes.
        external_panel::release();
        if let Some(app) = self.app.as_mut() {
            app.wait_for_saving();
            app.wait_for_exporting();
            app.save_settings();
            app.leave_session();
            // Restart after an update: the new version starts last, when
            // the settings and the session are written.
            #[cfg(not(target_arch = "wasm32"))]
            app.installer.run_pending();
        }
    }
}
