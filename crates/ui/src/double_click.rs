//! How soon a second press must follow a click for the two to count as a
//! double click.

use std::time::Duration;

#[cfg(all(target_os = "macos", not(any(test, feature = "testing"))))]
#[path = "double_click+macos.rs"]
mod os;
#[cfg(all(not(target_os = "macos"), not(any(test, feature = "testing"))))]
#[path = "double_click+linux.rs"]
mod os;

/// How long after a click a second press makes it a double click, as the
/// system counts clicks.
#[cfg(not(any(test, feature = "testing")))]
pub fn interval() -> Duration {
    os::interval()
}

/// In a test, half a second, macOS's own default, whatever the system
/// running it is set to.
#[cfg(any(test, feature = "testing"))]
pub fn interval() -> Duration {
    Duration::from_millis(500)
}
