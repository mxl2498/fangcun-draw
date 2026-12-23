mod app_icon;
mod epi_integration;
mod event_loop_context;
pub mod run;

#[cfg(target_os = "macos")]
pub(crate) mod macos;

/// File storage which can be used by native backends.
#[cfg(feature = "persistence")]
pub mod file_storage;

pub(crate) mod winit_integration;

// TraceDraw: a maximized window is not given its size again once made
// (see vendor/README.md, #787).
mod window_start;

// TraceDraw: a window kept off the taskbar is owned by the main window on
// Windows (see vendor/README.md, #6640).
mod tool_window;

// TraceDraw: the application may keep a paste shortcut from egui-winit's
// clipboard text read (see vendor/README.md, #1488).
pub(crate) mod paste_gate;

// TraceDraw: windows are centred where the primary monitor lies on the
// desktop (see vendor/README.md, #1800).
pub(crate) mod monitor_place;

// TraceDraw: input kept while the window is minimized keeps one list of
// hovered files (see vendor/README.md, #3058).
mod pending_input;

// TraceDraw: a program run from a macOS app bundle leaves the Dock the
// bundle's own icon (see vendor/README.md, #5985).
pub(crate) mod app_bundle;

// TraceDraw: a lost graphics card stops the painting, not the program
// (see vendor/README.md, #5610).
pub(crate) mod card_lost;

#[cfg(feature = "glow")]
mod glow_integration;

// TraceDraw: the fixed-function painter of the OpenGL renderer (see
// vendor/README.md).
#[cfg(feature = "glow")]
mod fixed_function_geometry;
#[cfg(feature = "glow")]
mod fixed_function_painter;
#[cfg(feature = "glow")]
mod gl_painter;

#[cfg(feature = "wgpu_no_default_features")]
mod wgpu_integration;
