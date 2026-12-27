use std::ffi::CString;
use std::os::unix::ffi::OsStrExt as _;

use super::*;

const QUARANTINE: &std::ffi::CStr = c"com.apple.quarantine";

fn path(path: &Path) -> CString {
    CString::new(path.as_os_str().as_bytes()).unwrap()
}

/// `name` set on `at`, not on what a link names.
fn set(at: &Path, name: &std::ffi::CStr) {
    let value = b"0083;00000000;Safari;";
    // SAFETY: C strings and a value that live through the call.
    let set = unsafe {
        libc::setxattr(
            path(at).as_ptr(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            libc::XATTR_NOFOLLOW,
        )
    };
    assert_eq!(set, 0, "{}: {}", at.display(), io::Error::last_os_error());
}

/// Whether `at` has `name`, not what a link names.
fn has(at: &Path, name: &std::ffi::CStr) -> bool {
    // SAFETY: C strings that live through the call; no value asked for.
    let size = unsafe {
        libc::getxattr(
            path(at).as_ptr(),
            name.as_ptr(),
            std::ptr::null_mut(),
            0,
            0,
            libc::XATTR_NOFOLLOW,
        )
    };
    size >= 0
}

/// Each thing in `app`, it too.
fn everything(app: &Path) -> Vec<PathBuf> {
    let mut found = vec![app.to_owned()];
    if !fs::symlink_metadata(app).unwrap().is_symlink() && app.is_dir() {
        for entry in fs::read_dir(app).unwrap() {
            found.extend(everything(&entry.unwrap().path()));
        }
    }
    found
}

#[test]
fn plays_moved_is_let_go_of_by_the_quarantine_of_what_was_downloaded() {
    let folder = test_folder("moving-quarantine");
    let moving = downloaded(&folder);
    let outside = folder.join("outside");
    fs::write(&outside, b"").unwrap();
    set(&outside, QUARANTINE);
    symlink(&outside, moving.from.join("Contents/outside")).unwrap();
    let inside_outside = folder.join("Elsewhere/inside");
    fs::create_dir_all(inside_outside.parent().unwrap()).unwrap();
    fs::write(&inside_outside, b"").unwrap();
    set(&inside_outside, QUARANTINE);
    symlink(
        folder.join("Elsewhere"),
        moving.from.join("Contents/Elsewhere"),
    )
    .unwrap();
    for at in everything(&moving.from) {
        if !fs::symlink_metadata(&at).unwrap().is_symlink() {
            set(&at, QUARANTINE);
        }
    }
    set(
        &moving.from.join("Contents/MacOS/plays"),
        c"com.example.kept",
    );

    let to = moving.move_app().unwrap();
    for at in everything(&to) {
        assert!(!has(&at, QUARANTINE), "{}", at.display());
    }
    assert!(has(&to.join("Contents/MacOS/plays"), c"com.example.kept"));
    assert!(has(&outside, QUARANTINE), "what a link names is left");
    assert!(has(&inside_outside, QUARANTINE), "and what's in it");
}

/// Where a part of it can't be let go of by its quarantine, macOS would go
/// on running it from a copy: it stays where it was downloaded, and the one
/// already in Applications stays there.
#[test]
fn plays_isnt_moved_where_its_quarantine_cant_be_removed() {
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("moving-quarantine-kept");
    let moving = downloaded(&folder);
    let there = folder.join("Applications/Plays.app");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("older"), b"").unwrap();
    set(&moving.from, QUARANTINE);
    let unread = Path::new("Contents/Resources");
    let readable = |app: &Path, mode: u32| {
        fs::set_permissions(app.join(unread), fs::Permissions::from_mode(mode))
    };
    readable(&moving.from, 0o000).unwrap();
    let moved = moving.move_app();
    // Wherever it is.
    let _ = readable(&there, 0o750);
    let _ = readable(&moving.from, 0o750);
    assert!(moved.is_err());
    assert_eq!(names(&folder.join("Applications")), ["Plays.app"]);
    assert!(there.join("older").exists(), "the one there");
    is_app(&moving.from);
}

#[test]
fn extended_attributes_are_copied_with_an_app() {
    let folder = test_folder("moving-copy-attributes");
    app(&folder.join("From.app"));
    set(
        &folder.join("From.app/Contents/MacOS/plays"),
        c"com.example.kept",
    );
    copy(&folder.join("From.app"), &folder.join("To.app")).unwrap();
    assert!(has(
        &folder.join("To.app/Contents/MacOS/plays"),
        c"com.example.kept"
    ));
}

#[test]
fn an_app_macos_doesnt_run_from_a_copy_isnt_offered_to_move() {
    let folder = test_folder("moving-not-translocated");
    app(&folder.join("Plays.app"));
    assert_eq!(super::super::os::original(&folder.join("Plays.app")), None);
    assert!(offered().is_none(), "the tests, not an app");
}
