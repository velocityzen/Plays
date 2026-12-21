//! X11, where gpui moves windows itself, and Wayland, where the compositor
//! places them.

use gpui::{App, Bounds, Pixels, Point, Window};

/// Only macOS says which screen has the mouse.
pub fn with_mouse() -> Option<u32> {
    None
}

/// Nor where on it the mouse is.
pub fn mouse() -> Option<(u32, Point<Pixels>)> {
    None
}

/// None: gpui's names are all there is.
pub fn names() -> Vec<(u32, String)> {
    Vec::new()
}

/// No: only macOS says which screen is the computer's own.
pub fn is_built_in(_: u32) -> bool {
    false
}

/// Not known: gpui's bounds are all there is.
pub fn pixels(_: u32) -> Option<(u32, u32)> {
    None
}

/// No: Plays fits HDR to SDR here.
pub fn shows_hdr(_: u32) -> bool {
    false
}

/// Nothing: gpui moves a window going full screen.
pub fn move_to(_: &Window, _: u32, _: &App) {}

/// `window` at `bounds`: a screen's bounds and a window's are both the
/// screen's on X11.
pub fn put(window: &Window, _: u32, bounds: Bounds<Pixels>, _: &App) {
    window.set_frame(bounds);
}

pub fn placed_by_compositor() -> bool {
    #[cfg(target_os = "linux")]
    return gpui::guess_compositor() == "Wayland";
    #[cfg(not(target_os = "linux"))]
    false
}
