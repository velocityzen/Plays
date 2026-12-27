//! The traffic lights of macOS, which are the close, minimize and zoom buttons
//! of a window.
//!
//! They can fade together with the controls over a video. gpui cannot hide
//! them, so this module changes the buttons of the window directly.

use std::time::Duration;

use gpui::Window;

/// Fades the traffic lights of a window in or out.
///
/// `over` is the duration of the fade. The function does nothing on other
/// systems than macOS.
pub fn set_visible(window: &Window, visible: bool, over: Duration) {
    os::set_visible(window, visible, over);
}

/// Returns the position of the top left corner of the close button in the
/// window, and whether the button is visible.
///
/// Returns `None` if the window has no close button. The function exists only
/// on macOS, for the smoke tests of the app.
#[cfg(all(target_os = "macos", feature = "smoke"))]
pub fn close_button_position(window: &Window) -> Option<(gpui::Point<gpui::Pixels>, bool)> {
    os::close_button_position(window)
}

#[cfg(target_os = "macos")]
#[path = "traffic_lights+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "traffic_lights+linux.rs"]
mod os;
