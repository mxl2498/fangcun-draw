//! TraceDraw: on Windows a window kept off the taskbar
//! (`ViewportBuilder::with_taskbar(false)`), as a panel in a window of
//! its own, is owned by the main window (#6640). An owned window stays
//! above its owner, comes to the front with it and is hidden while it
//! is minimized. Unowned, a panel on another monitor stayed behind the
//! programs used in between when the main window was brought back, and
//! could be reached only through the taskbar, one panel at a time.
//! Other systems are left as they are.

#[cfg(target_os = "windows")]
static ROOT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Remember `window` as the main window the panels' windows belong to.
pub fn note_root(window: &winit::window::Window) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
        if let Ok(h) = window.window_handle() {
            if let RawWindowHandle::Win32(h) = h.as_raw() {
                ROOT.store(h.hwnd.get(), std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

/// `attributes`, owned by the main window when `builder` keeps the
/// window off the taskbar and the main window is known.
pub fn owned(
    attributes: winit::window::WindowAttributes,
    builder: &egui::ViewportBuilder,
) -> winit::window::WindowAttributes {
    #[cfg(target_os = "windows")]
    {
        let root = ROOT.load(std::sync::atomic::Ordering::Relaxed);
        if builder.taskbar == Some(false) && root != 0 {
            use winit::platform::windows::WindowAttributesExtWindows as _;
            return attributes.with_owner_window(root);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = builder;
    attributes
}
