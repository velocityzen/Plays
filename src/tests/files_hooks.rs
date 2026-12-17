//! A test's helpers for the app's files: folders of its own, gone as it
//! ends, and what a file's permissions say.

use std::fs;
use std::path::{Path, PathBuf};

use super::Folder;

impl Folder {
    /// A folder of a test's own, named for it: see `test_folder`.
    pub fn for_test(name: &str) -> Self {
        Self(Some(test_folder(name)))
    }
}

/// A folder of a test's own: `name` and the process's id in `plays-tests`
/// in the temp folder, with nothing in it yet. Nothing is left there
/// either: it goes, with all the test put in it, as the test ends.
pub fn test_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("{name}-{}", std::process::id()));
    gone_as_test_ends(folder)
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
        skipped::skip(skipped::Need::Unprivileged, "root goes past permissions");
    }
    hold
}

pub use test_folders::gone_as_test_ends;

/// Folders of a test's own, removed as the test ends, whether it passed or
/// failed: as its thread ends, each test running on one of its own.
mod test_folders {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};

    thread_local! {
        /// The folders made for the test on this thread.
        static MADE: Made = const { Made(RefCell::new(Vec::new())) };
    }

    struct Made(RefCell<Vec<PathBuf>>);

    impl Drop for Made {
        fn drop(&mut self) {
            for folder in self.0.get_mut().drain(..) {
                remove(&folder);
            }
        }
    }

    /// `folder`, rid of what a run before left there, and removed with
    /// all in it as the test ends.
    pub fn gone_as_test_ends(folder: PathBuf) -> PathBuf {
        remove(&folder);
        MADE.with(|made| made.0.borrow_mut().push(folder.clone()));
        folder
    }

    fn remove(folder: &Path) {
        // Opened first, as a test may have shut it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).ok();
        }
        fs::remove_dir_all(folder).ok();
    }
}
