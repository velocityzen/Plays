//! Plays: the files picked in the desktop portal's file picker, as paths.
//! The portal names them by URI, and ashpd's `Uri` doesn't read them.

use std::path::PathBuf;

/// The file at `uri`, if it's one on this computer.
pub(super) fn picked_file(uri: &ashpd::Uri) -> Option<PathBuf> {
    let uri = url::Url::parse(uri.as_str()).ok()?;
    // `to_file_path` takes any scheme.
    (uri.scheme() == "file").then(|| uri.to_file_path().ok())?
}

#[cfg(test)]
#[path = "tests/picked_file.rs"]
mod tests;
