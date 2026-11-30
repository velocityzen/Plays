//! Moving Plays to Applications from where it was downloaded: macOS runs
//! a downloaded app from a read-only copy of its own until it's moved, and
//! Plays can't update itself there.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
#[path = "moving+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "moving+linux.rs"]
mod os;

pub use os::offered;
use os::unquarantine;

/// Plays where it was downloaded, to move.
#[derive(Clone, Debug)]
pub struct Moving {
    /// The app as it was downloaded, not macOS's copy of it.
    pub from: PathBuf,
    /// The folders it goes to: the first that can be written to.
    pub into: Vec<PathBuf>,
    /// Puts away an app already where it goes: to the Trash.
    pub trash: fn(&Path) -> io::Result<()>,
}

impl Moving {
    /// Move the app into the first folder it can go to, an app of its name
    /// there put away first; where it went.
    pub fn go(&self) -> io::Result<PathBuf> {
        let name = self
            .from
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it has no name"))?;
        for folder in &self.into {
            fs::create_dir_all(folder)?;
            if writable(folder) {
                return self.go_into(folder, name);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no Applications folder can be written to",
        ))
    }

    fn go_into(&self, folder: &Path, name: &OsStr) -> io::Result<PathBuf> {
        let to = folder.join(name);
        if fs::symlink_metadata(&to).is_ok() {
            (self.trash)(&to)?;
        }
        match fs::rename(&self.from, &to) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::CrossesDevices => carry(&self.from, &to)?,
            Err(err) => return Err(err),
        }
        unquarantine(&to)?;
        Ok(to)
    }
}

/// `from` copied to `to`, as from another disk, and removed where it can
/// be: not from a disk image, which can't be written to. No part of it is
/// left at `to` if it can't be copied whole.
pub(super) fn carry(from: &Path, to: &Path) -> io::Result<()> {
    if let Err(err) = copy(from, to) {
        let _ = fs::remove_dir_all(to);
        return Err(err);
    }
    if let Err(err) = fs::remove_dir_all(from) {
        log::warn!("{} is left where it was: {err}", from.display());
    }
    Ok(())
}

/// Whether `folder` can be written to, by this user.
fn writable(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a C string that lives through the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// `from`, a folder, copied to `to` as it is: its links as links, its
/// files with their permissions and extended attributes.
pub(super) fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(from)?;
    if kind.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    } else if kind.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::set_permissions(to, kind.permissions())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

#[cfg(test)]
#[path = "../tests/moving.rs"]
mod tests;
