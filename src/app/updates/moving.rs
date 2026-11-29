//! Moving Plays to Applications from where it was downloaded: macOS runs
//! a downloaded app from a read-only copy of its own until it's moved, and
//! Plays can't update itself there.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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

/// Plays where it was downloaded, if macOS runs it from a copy of that: to
/// move to `/Applications`, or to `~/Applications` where that can't be
/// written to.
#[cfg(target_os = "macos")]
pub fn offered() -> Option<Moving> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))?;
    let from = mac::original(bundle)?;
    let home = dirs::home_dir()?;
    Some(Moving {
        from,
        into: vec!["/Applications".into(), home.join("Applications")],
        trash: mac::trash,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn offered() -> Option<Moving> {
    None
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

/// What's in `app` let go of by macOS's quarantine of what was downloaded,
/// so macOS doesn't run it from a copy again: it was opened once, so it
/// was let run.
#[cfg(target_os = "macos")]
pub(super) fn unquarantine(app: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(app.as_os_str().as_bytes())?;
    // SAFETY: both are C strings that live through the call.
    let removed = unsafe {
        libc::removexattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            libc::XATTR_NOFOLLOW,
        )
    };
    let err = io::Error::last_os_error();
    if removed != 0 && err.raw_os_error() != Some(libc::ENOATTR) {
        return Err(err);
    }
    if fs::symlink_metadata(app)?.is_dir() {
        for entry in fs::read_dir(app)? {
            unquarantine(&entry?.path())?;
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn unquarantine(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::ptr;

    use core_foundation::base::{Boolean, TCFType};
    use core_foundation::error::CFErrorRef;
    use core_foundation::url::{CFURL, CFURLRef};
    use objc::runtime::{BOOL, NO, Object};
    use objc::{class, msg_send, sel, sel_impl};

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecTranslocateIsTranslocatedURL(
            path: CFURLRef,
            translocated: *mut bool,
            error: *mut CFErrorRef,
        ) -> Boolean;
        fn SecTranslocateCreateOriginalPathForURL(
            translocated: CFURLRef,
            error: *mut CFErrorRef,
        ) -> CFURLRef;
    }

    /// Where the app `bundle` was downloaded, if macOS runs it from a copy
    /// of that.
    pub fn original(bundle: &Path) -> Option<PathBuf> {
        let url = CFURL::from_path(bundle, true)?;
        let mut translocated = false;
        // SAFETY: `url` is a URL that lives through the call, and the
        // error, which may be null, isn't asked for.
        let asked = unsafe {
            SecTranslocateIsTranslocatedURL(
                url.as_concrete_TypeRef(),
                &mut translocated,
                ptr::null_mut(),
            )
        };
        if asked == 0 || !translocated {
            return None;
        }
        // SAFETY: as above.
        let original = unsafe {
            SecTranslocateCreateOriginalPathForURL(url.as_concrete_TypeRef(), ptr::null_mut())
        };
        if original.is_null() {
            return None;
        }
        // SAFETY: a URL a `Create` function made, which is ours to release.
        unsafe { CFURL::wrap_under_create_rule(original) }.to_path()
    }

    /// `path` put in the Trash, as Finder does.
    // objc's `msg_send!` asks for a cfg Plays hasn't.
    #[allow(unexpected_cfgs)]
    pub fn trash(path: &Path) -> io::Result<()> {
        let url = CFURL::from_path(path, path.is_dir())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it can't be named"))?;
        let mut error: *mut Object = ptr::null_mut();
        // SAFETY: a CFURL is an NSURL, toll-free bridged, that lives
        // through the call; the error, if any, is autoreleased.
        let trashed: BOOL = unsafe {
            let manager: *mut Object = msg_send![class!(NSFileManager), defaultManager];
            msg_send![manager, trashItemAtURL: url.as_concrete_TypeRef()
                resultingItemURL: ptr::null_mut::<*mut Object>()
                error: &mut error]
        };
        if trashed == NO {
            return Err(io::Error::other(format!(
                "{} can't be put in the Trash",
                path.display()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/moving.rs"]
mod tests;
