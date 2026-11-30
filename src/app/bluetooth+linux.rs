//! None listed: on Linux they're connected from the desktop.

use super::Paired;

pub fn paired() -> Vec<Paired> {
    Vec::new()
}

pub fn connect(address: &str) -> Result<(), String> {
    Err(format!(
        "{address}: Plays connects Bluetooth devices only on macOS"
    ))
}
