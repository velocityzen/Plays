use std::time::Duration;

use objc2_app_kit::NSEvent;

/// The double-click speed set in System Settings, which AppKit counts
/// clicks by.
pub fn interval() -> Duration {
    Duration::from_secs_f64(NSEvent::doubleClickInterval())
}
