use std::time::Duration;

/// Returns 400 ms, which is the interval that gpui uses on X11 and Wayland.
///
/// The value must be the same as `DOUBLE_CLICK_INTERVAL` in
/// vendor/gpui/src/platform/linux/platform.rs.
pub fn interval() -> Duration {
    Duration::from_millis(400)
}
