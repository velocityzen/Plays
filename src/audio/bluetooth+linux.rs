//! Paired Bluetooth devices on Linux.
//!
//! Plays lists none, because the desktop connects them.

use super::Paired;

/// Returns an empty list.
pub fn paired() -> Vec<Paired> {
    Vec::new()
}

/// Always returns an error, because Plays connects Bluetooth devices only on
/// macOS.
pub fn connect(address: &str) -> Result<(), String> {
    Err(format!(
        "{address}: Plays connects Bluetooth devices only on macOS"
    ))
}
