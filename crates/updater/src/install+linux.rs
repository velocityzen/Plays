//! An update swapped in by a rename over the executable.

use std::fs;
use std::path::Path;

use super::swap_aside;
use crate::Result;
use crate::package::remove;

/// The update at `staged` renamed over the install at `path`, a file, at
/// once, else moved aside to `old` first; the install it replaced goes.
pub(super) fn swap(staged: &Path, path: &Path, old: &Path) -> Result<()> {
    if path.is_file() {
        fs::rename(staged, path)?;
        return Ok(());
    }
    swap_aside(staged, path, old)?;
    remove(old);
    Ok(())
}
