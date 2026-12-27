use std::time::Duration;

use gpui::Window;

/// Does nothing, because only macOS has traffic lights.
pub fn set_visible(_: &Window, _: bool, _: Duration) {}
