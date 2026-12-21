use std::time::Duration;

/// 400 ms: gpui counts a press that soon after a click, on X11 and
/// Wayland alike, as a double click (`DOUBLE_CLICK_INTERVAL` in
/// vendor/gpui/src/platform/linux/platform.rs).
pub fn interval() -> Duration {
    Duration::from_millis(400)
}
