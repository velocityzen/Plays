//! The move of a downloaded app on macOS.
//!
//! macOS puts a mark on downloaded files, called quarantine. It runs an app
//! with this mark from a temporary copy, which is called translocation. This
//! module finds the original app, removes the mark, and moves files to the
//! Trash.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr;

use core_foundation::base::{Boolean, TCFType};
use core_foundation::error::CFErrorRef;
use core_foundation::url::{CFURL, CFURLRef};
use objc2_foundation::{NSFileManager, NSURL};

use super::Moving;

/// Returns the downloaded app if macOS runs Plays from a copy of it, or else
/// `None`.
///
/// The destination is `/Applications`, or `~/Applications` if the user cannot
/// write to the first one.
pub fn offered() -> Option<Moving> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))?;
    let from = original(bundle)?;
    let home = dirs::home_dir()?;
    Some(Moving {
        from,
        destinations: vec!["/Applications".into(), home.join("Applications")],
        trash,
    })
}

/// Removes the quarantine mark from `app` and everything in it.
///
/// macOS then runs the app from its own place. The user already allowed the
/// app to run when they opened it the first time.
pub fn unquarantine(app: &Path) -> io::Result<()> {
    let path = CString::new(app.as_os_str().as_bytes())?;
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

/// Returns the path of the downloaded app if `bundle` is a temporary copy of
/// macOS, or else `None`.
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

/// Moves `path` to the Trash.
pub fn trash(path: &Path) -> io::Result<()> {
    let url = if path.is_dir() {
        NSURL::from_directory_path(path)
    } else {
        NSURL::from_file_path(path)
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it can't be named"))?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|_| io::Error::other(format!("{} can't be put in the Trash", path.display())))
}
