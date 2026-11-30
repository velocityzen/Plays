use std::io;
use std::path::Path;

use super::Moving;

/// None: only macOS runs a downloaded app from a copy of its own.
pub fn offered() -> Option<Moving> {
    None
}

/// Nothing: there's no quarantine to lift.
pub fn unquarantine(_: &Path) -> io::Result<()> {
    Ok(())
}
