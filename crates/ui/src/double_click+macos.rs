use std::time::Duration;

use objc2_app_kit::NSEvent;

/// Returns the double-click speed from System Settings.
pub fn interval() -> Duration {
    Duration::from_secs_f64(NSEvent::doubleClickInterval())
}
