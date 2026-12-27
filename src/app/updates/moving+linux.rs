//! The move of a downloaded app, which only macOS needs.

use std::io;
use std::path::Path;

use super::Moving;

/// Always returns `None`, because only macOS runs a downloaded app from a
/// copy.
pub fn offered() -> Option<Moving> {
    None
}

/// Does nothing, because only macOS puts downloads into quarantine.
pub fn unquarantine(_: &Path) -> io::Result<()> {
    Ok(())
}
