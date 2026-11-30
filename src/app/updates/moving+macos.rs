//! macOS's copy of a downloaded app, found out, and the Trash.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr;

use core_foundation::base::{Boolean, TCFType};
use core_foundation::error::CFErrorRef;
use core_foundation::url::{CFURL, CFURLRef};
use objc::runtime::{BOOL, NO, Object};
use objc::{class, msg_send, sel, sel_impl};

use super::Moving;

/// Plays where it was downloaded, if macOS runs it from a copy of that: to
/// move to `/Applications`, or to `~/Applications` where that can't be
/// written to.
pub fn offered() -> Option<Moving> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))?;
    let from = original(bundle)?;
    let home = dirs::home_dir()?;
    Some(Moving {
        from,
        into: vec!["/Applications".into(), home.join("Applications")],
        trash,
    })
}

/// What's in `app` let go of by macOS's quarantine of what was downloaded,
/// so macOS doesn't run it from a copy again: it was opened once, so it
/// was let run.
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
