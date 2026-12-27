//! Moves the running executable to another name, and puts the update in its
//! place.

use std::path::Path;

use super::swap_aside;
use crate::Result;

/// The update at `staged` swapped in for the install at `path`, which is
/// moved aside to `old` and stays there until `clean`: Windows can't
/// remove an executable while it runs.
pub(super) fn swap(staged: &Path, path: &Path, old: &Path) -> Result<()> {
    swap_aside(staged, path, old)
}
