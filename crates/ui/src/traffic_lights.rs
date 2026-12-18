//! Fading the macOS traffic lights in and out with the video controls. gpui
//! draws them over the video but has no way to hide them, so this goes to the
//! window's standard buttons directly.

use std::time::Duration;

use gpui::Window;

/// Fade the window's traffic lights in or out, `over` that long, where
/// they are. Does nothing on other systems.
pub fn set_visible(window: &Window, visible: bool, over: Duration) {
    os::set_visible(window, visible, over);
}

/// Where the window's close button's top-left corner is in it, and whether
/// the traffic lights show, for smoke runs to check. macOS only.
#[cfg(all(target_os = "macos", feature = "smoke"))]
pub fn placed(window: &Window) -> Option<(gpui::Point<gpui::Pixels>, bool)> {
    os::placed(window)
}

#[cfg(target_os = "macos")]
#[path = "traffic_lights+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "traffic_lights+linux.rs"]
mod os;
