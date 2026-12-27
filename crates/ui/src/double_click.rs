//! The time limit for a double click.

use std::time::Duration;

#[cfg(all(target_os = "macos", not(any(test, feature = "testing"))))]
#[path = "double_click+macos.rs"]
mod os;
#[cfg(all(not(target_os = "macos"), not(any(test, feature = "testing"))))]
#[path = "double_click+linux.rs"]
mod os;

/// Returns the longest time between two clicks that count as a double click.
///
/// On macOS, this is the setting of the user. On Linux, it is 400 ms.
#[cfg(not(any(test, feature = "testing")))]
pub fn interval() -> Duration {
    os::interval()
}

/// Returns half a second in tests, so that the result does not depend on the
/// settings of the system.
#[cfg(any(test, feature = "testing"))]
pub fn interval() -> Duration {
    Duration::from_millis(500)
}
