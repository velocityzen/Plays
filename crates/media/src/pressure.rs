//! The system's memory pressure, as it says, which the frame caches keep
//! less under (`frame_cache::pressure`): on macOS from a dispatch source,
//! on Linux from PSI triggers, where its kernel has them.

use super::frame_cache::Pressure;

#[cfg(target_os = "linux")]
#[path = "pressure+linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "pressure+macos.rs"]
mod os;

/// Have the frame caches follow the system's memory pressure from now on.
pub fn watch() {
    os::watch();
}

/// What a dispatch memory-pressure source's `data` says: its flags of
/// normal (1), a warning (2) and critical (4), the worst of those set.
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

/// What PSI's triggers say, as some tasks or all of them stalled on
/// memory, or neither for a while.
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
