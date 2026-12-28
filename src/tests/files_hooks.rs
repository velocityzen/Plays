//! A test's helpers for the app's files: folders of its own, gone as it
//! ends, and what a file's permissions say.

use std::fs;
use std::path::Path;

use super::Folder;

pub use test_hooks::testing::{remove_after_test, test_folder};

impl Folder {
    /// A folder of a test's own, named for it: see `test_folder`.
    pub fn for_test(name: &str) -> Self {
        Self(Some(test_folder(name)))
    }

    /// The folder at `path`, as it is.
    pub fn for_path(path: &Path) -> Self {
        Self(Some(path.to_owned()))
    }
}

/// Who may do what with the file at `path`, as its permission bits say.
#[cfg(unix)]
pub fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Whether a file's permissions keep this process out: not when it's root,
/// which goes anywhere. A test that needs them says so where they don't.
pub fn permissions_hold_here() -> bool {
    // SAFETY: geteuid has no preconditions and can't fail.
    let hold = unsafe { libc::geteuid() } != 0;
    if !hold {
        test_skipped::skip(
            test_skipped::Need::Unprivileged,
            "root goes past permissions",
        );
    }
    hold
}
