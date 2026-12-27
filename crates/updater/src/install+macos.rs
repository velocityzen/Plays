//! Replaces the app bundle in one step with `renamex_np`, if the volume
//! supports it.

use std::io;
use std::path::Path;

use super::swap_aside;
use crate::Result;
use crate::package::remove;

/// The update at `staged` swapped in for the install at `path` at once,
/// else moved aside to `old` first; the install it replaced goes.
pub(super) fn swap(staged: &Path, path: &Path, old: &Path) -> Result<()> {
    match exchange(staged, path) {
        Ok(()) => {
            // Where the update was is now the install it replaced.
            remove(staged);
            return Ok(());
        }
        Err(err) => log::info!(
            "can't swap {} in at once ({err}), so moving it aside",
            path.display()
        ),
    }
    swap_aside(staged, path, old)?;
    remove(old);
    Ok(())
}

/// `a` and `b` swapped, at once.
#[allow(unsafe_code)]
fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: both are NUL-terminated paths, alive through the call, which
    // only reads them.
    let swapped = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    if swapped == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
