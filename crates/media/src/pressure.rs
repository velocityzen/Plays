//! The memory pressure of the system.
//!
//! Memory pressure tells how much the system needs memory back from programs.
//! The frame caches keep fewer frames when it is high. See
//! [`Files::set_pressure`]. macOS reports it
//! through a dispatch source, and Linux through PSI (pressure stall
//! information) if its kernel supports that.

use std::sync::Arc;

use super::frame_cache::{Files, Pressure};

#[cfg(target_os = "linux")]
#[path = "pressure+linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "pressure+macos.rs"]
mod os;

/// Starts to follow the memory pressure of the system, and passes each change
/// to `files`. It continues for as long as the program runs, so call it once for
/// each value.
pub fn watch(files: Arc<Files>) {
    os::watch(files);
}

/// Converts the `data` of a dispatch source for memory pressure on macOS.
///
/// The value has a flag for normal (1), warning (2) and critical (4). The
/// result is the most serious flag that is set.
#[cfg(any(target_os = "macos", test, feature = "testing"))]
pub fn of_dispatch(data: usize) -> Pressure {
    if data & 4 != 0 {
        Pressure::Critical
    } else if data & 2 != 0 {
        Pressure::Warning
    } else {
        Pressure::Normal
    }
}

/// Converts what the PSI triggers of Linux report.
///
/// `some` tells whether some tasks waited for memory, and `all` whether all
/// tasks did. Both are `false` after a time without waits.
#[cfg(any(target_os = "linux", test, feature = "testing"))]
pub fn of_stalls(some: bool, all: bool) -> Pressure {
    match (some, all) {
        (_, true) => Pressure::Critical,
        (true, false) => Pressure::Warning,
        (false, false) => Pressure::Normal,
    }
}

#[cfg(test)]
#[path = "tests/pressure.rs"]
mod tests;
