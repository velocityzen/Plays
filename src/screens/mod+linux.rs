//! The screens on Linux: X11, where gpui moves the windows, and Wayland, where
//! the compositor chooses their places.

use gpui::{App, Bounds, Pixels, Point, Window};

/// Returns `None`, because only macOS tells which screen has the mouse.
pub fn with_mouse() -> Option<u32> {
    None
}

/// Returns `None`, because only macOS tells where the mouse is.
pub fn mouse() -> Option<(u32, Point<Pixels>)> {
    None
}

/// Returns an empty list. The caller then uses the names from gpui.
pub fn names() -> Vec<(u32, String)> {
    Vec::new()
}

/// Returns `false`, because only macOS tells which screen is a part of the
/// computer.
pub fn is_built_in(_: u32) -> bool {
    false
}

/// Returns `None`. The caller then uses the size from gpui.
pub fn pixels(_: u32) -> Option<(u32, u32)> {
    None
}

/// Returns `false`, because Plays converts HDR to SDR on Linux.
pub fn shows_hdr(_: u32) -> bool {
    false
}

/// Does nothing, because gpui moves the window when it goes to full screen.
pub fn move_to(_: &Window, _: u32, _: &App) {}

/// Moves `window` to `bounds`. On X11, these are relative to the desktop, so
/// the screen is not needed.
pub fn put(window: &Window, _: u32, bounds: Bounds<Pixels>, _: &App) {
    window.set_frame(bounds);
}

/// Returns `true` on Wayland, and `false` on X11.
pub fn placed_by_compositor() -> bool {
    #[cfg(target_os = "linux")]
    return gpui::guess_compositor() == "Wayland";
    #[cfg(not(target_os = "linux"))]
    false
}
