//! Fading the macOS traffic lights in and out with the video controls. gpui
//! draws them over the video but has no way to hide them, so this goes to the
//! window's standard buttons directly.

use gpui::Window;

/// Fade the window's traffic lights in or out. Does nothing on other systems.
pub fn set_visible(window: &Window, visible: bool) {
    os::set_visible(window, visible);
}

// objc's message macros test a `cargo-clippy` feature this crate doesn't have.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
#[path = "traffic_lights+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "traffic_lights+linux.rs"]
mod os;
