//! The move of Plays from where it was downloaded to the Applications folder.
//!
//! macOS runs a downloaded app from a read-only copy until the user moves the
//! app. Plays cannot update itself in that copy.

use std::ffi::{OsStr, OsString};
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

/// A downloaded app that can be moved, and the folders to move it to.
#[derive(Clone, Debug)]
pub struct Moving {
    /// The downloaded app, not the copy from which macOS runs it.
    pub from: PathBuf,
    /// The folders to try, in order. The app goes to the first one that is
    /// writable. A folder that does not exist is created.
    pub destinations: Vec<PathBuf>,
    /// Moves an app to the Trash. This is for an app that is already at the
    /// destination.
    pub trash: fn(&Path) -> io::Result<()>,
}

impl Moving {
    /// Moves the app into the first writable folder, and returns its new path.
    ///
    /// An app with the same name in that folder goes to the Trash, but only
    /// when the new app is ready to take its place. If the folder is on another
    /// disk, the app is copied and the original is then removed, if possible.
    ///
    /// # Errors
    ///
    /// Returns an error if no folder is writable or the move fails. Both apps
    /// then stay where they were.
    pub fn move_app(&self) -> io::Result<PathBuf> {
        let name = self
            .from
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it has no name"))?;
        for folder in &self.destinations {
            if let Err(err) = fs::create_dir_all(folder) {
                log::warn!("{} can't be made: {err}", folder.display());
                continue;
            }
            if writable(folder) {
                return self.go_into(folder, name);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no Applications folder can be written to",
        ))
    }

    /// The app put in `folder` as `name`: first beside it, by a hidden name,
    /// so an app already there stays till this one is whole and let go of by
    /// its quarantine.
    fn go_into(&self, folder: &Path, name: &OsStr) -> io::Result<PathBuf> {
        let to = folder.join(name);
        let mut hidden = OsString::from(".");
        hidden.push(name);
        hidden.push(format!(".{}", std::process::id()));
        let beside = folder.join(hidden);
        match fs::rename(&self.from, &beside) {
            Ok(()) => self.take_place(&beside, &to).inspect_err(|_| {
                if let Err(err) = fs::rename(&beside, &self.from) {
                    log::error!("the app is left at {}: {err}", beside.display());
                }
            })?,
            Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
                carry(&self.from, &beside, |app| self.take_place(app, &to))?;
            }
            Err(err) => return Err(err),
        }
        Ok(to)
    }

    /// `app`, beside `to`, put there, for an app already there, which goes
    /// to the Trash.
    fn take_place(&self, app: &Path, to: &Path) -> io::Result<()> {
        unquarantine(app)?;
        if fs::symlink_metadata(to).is_ok() {
            (self.trash)(to)?;
        }
        fs::rename(app, to)
    }
}

/// `from` copied to `beside`, as from another disk, then put where it goes
/// by `place`, and removed where it can be: not from a disk image, which
/// can't be written to. No part of the copy is left if it can't be copied
/// whole or put there, and `from` is then kept.
pub(super) fn carry(
    from: &Path,
    beside: &Path,
    place: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if let Err(err) = copy(from, beside).and_then(|()| place(beside)) {
        let _ = fs::remove_dir_all(beside);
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
