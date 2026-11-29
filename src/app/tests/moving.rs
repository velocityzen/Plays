use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::files::test_folder;

/// An app bundle at `path`: a program, its resources in a folder only its
/// owner and group read, and a link among them.
fn app(path: &Path) {
    let program = path.join("Contents/MacOS/plays");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(&program, b"program").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let resources = path.join("Contents/Resources");
    fs::create_dir_all(&resources).unwrap();
    fs::write(resources.join("icon"), b"icon").unwrap();
    symlink("../MacOS/plays", resources.join("link")).unwrap();
    fs::set_permissions(&resources, fs::Permissions::from_mode(0o750)).unwrap();
}

/// Each folder in `app`, it too, made so its owner can write to it, or
/// can't.
fn writable_folders(app: &Path, writable: bool) {
    for entry in fs::read_dir(app).unwrap() {
        let path = entry.unwrap().path();
        if !fs::symlink_metadata(&path).unwrap().is_symlink() && path.is_dir() {
            writable_folders(&path, writable);
        }
    }
    let mode = fs::metadata(app).unwrap().permissions().mode();
    let mode = if writable {
        mode | 0o200
    } else {
        mode & !0o200
    };
    fs::set_permissions(app, fs::Permissions::from_mode(mode)).unwrap();
}

/// Whether `path` is the app `app` made.
#[track_caller]
fn is_app(path: &Path) {
    let program = path.join("Contents/MacOS/plays");
    assert_eq!(fs::read(&program).unwrap(), b"program");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&program), 0o755);
    assert_eq!(mode(&path.join("Contents/Resources")), 0o750);
    assert_eq!(
        fs::read(path.join("Contents/Resources/icon")).unwrap(),
        b"icon"
    );
    assert_eq!(
        fs::read_link(path.join("Contents/Resources/link")).unwrap(),
        Path::new("../MacOS/plays")
    );
}

/// Each thing put in the test's Trash, by name.
fn trash_here(path: &Path) -> io::Result<()> {
    let trash = path.parent().unwrap().parent().unwrap().join("Trash");
    fs::create_dir_all(&trash)?;
    fs::rename(path, trash.join(path.file_name().unwrap()))
}

fn no_trash(path: &Path) -> io::Result<()> {
    Err(io::Error::other(format!("{} stays", path.display())))
}

/// Plays downloaded to `Downloads` in `folder`, to move to `Applications`
/// there, else `Home Applications`.
fn downloaded(folder: &Path) -> Moving {
    let from = folder.join("Downloads/Plays.app");
    app(&from);
    Moving {
        from,
        into: vec![
            folder.join("Applications"),
            folder.join("Home Applications"),
        ],
        trash: trash_here,
    }
}

/// `folder` made, and made so it can't be written to.
fn read_only(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
}

#[test]
fn plays_moves_to_applications_from_where_it_was_downloaded() {
    let folder = test_folder("moving-moves");
    let moving = downloaded(&folder);
    let to = moving.go().unwrap();
    assert_eq!(to, folder.join("Applications/Plays.app"));
    is_app(&to);
    assert!(!folder.join("Downloads/Plays.app").exists(), "nothing left");
}

#[test]
fn plays_moves_to_the_home_folders_applications_where_the_other_cant_be_written_to() {
    let folder = test_folder("moving-home");
    let moving = downloaded(&folder);
    read_only(&folder.join("Applications"));
    let to = moving.go().unwrap();
    assert_eq!(to, folder.join("Home Applications/Plays.app"));
    is_app(&to);
}

#[test]
fn plays_moves_nowhere_where_no_applications_can_be_written_to() {
    let folder = test_folder("moving-nowhere");
    let moving = downloaded(&folder);
    for into in &moving.into {
        read_only(into);
    }
    let err = moving.go().unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    is_app(&moving.from);
}

#[test]
fn a_plays_already_in_applications_goes_to_the_trash_for_it() {
    let folder = test_folder("moving-replaces");
    let mut moving = downloaded(&folder);
    let there = folder.join("Applications/Plays.app");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("older"), b"").unwrap();

    moving.trash = no_trash;
    assert!(moving.go().is_err(), "kept, as it can't go");
    assert!(there.join("older").exists());
    is_app(&moving.from);

    moving.trash = trash_here;
    is_app(&moving.go().unwrap());
    assert!(folder.join("Trash/Plays.app/older").exists());
}

#[test]
fn an_app_is_copied_as_it_is() {
    let folder = test_folder("moving-copy");
    app(&folder.join("From.app"));
    copy(&folder.join("From.app"), &folder.join("To.app")).unwrap();
    is_app(&folder.join("To.app"));
    is_app(&folder.join("From.app"));
    assert!(
        copy(&folder.join("From.app"), &folder.join("To.app")).is_err(),
        "not over another"
    );
}

#[test]
fn an_app_on_another_disk_is_copied_and_removed() {
    let folder = test_folder("moving-carried");
    app(&folder.join("From.app"));
    carry(&folder.join("From.app"), &folder.join("To.app")).unwrap();
    is_app(&folder.join("To.app"));
    assert!(!folder.join("From.app").exists(), "nothing left");
}

#[test]
fn an_app_on_a_disk_that_cant_be_written_to_is_copied_and_left() {
    let folder = test_folder("moving-carried-left");
    app(&folder.join("From.app"));
    writable_folders(&folder.join("From.app"), false);
    let carried = carry(&folder.join("From.app"), &folder.join("To.app"));
    writable_folders(&folder.join("From.app"), true);
    carried.unwrap();
    writable_folders(&folder.join("To.app"), true);
    is_app(&folder.join("To.app"));
    assert!(
        folder.join("From.app/Contents/MacOS/plays").exists(),
        "left"
    );
}

#[test]
fn an_app_that_cant_be_copied_whole_leaves_no_part_of_it() {
    let folder = test_folder("moving-carried-not");
    app(&folder.join("From.app"));
    let icon = folder.join("From.app/Contents/Resources/icon");
    fs::set_permissions(&icon, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(carry(&folder.join("From.app"), &folder.join("To.app")).is_err());
    assert!(!folder.join("To.app").exists(), "no part of it");
    assert!(
        folder.join("From.app/Contents/MacOS/plays").exists(),
        "kept"
    );
}

#[test]
fn an_app_with_no_name_isnt_moved() {
    let moving = Moving {
        from: PathBuf::from("/"),
        into: vec![test_folder("moving-unnamed")],
        trash: no_trash,
    };
    assert_eq!(moving.go().unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[cfg(target_os = "macos")]
mod mac {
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

        let to = moving.go().unwrap();
        for at in everything(&to) {
            assert!(!has(&at, QUARANTINE), "{}", at.display());
        }
        assert!(has(&to.join("Contents/MacOS/plays"), c"com.example.kept"));
        assert!(has(&outside, QUARANTINE), "what a link names is left");
        assert!(has(&inside_outside, QUARANTINE), "and what's in it");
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
        assert_eq!(super::super::mac::original(&folder.join("Plays.app")), None);
        assert!(offered().is_none(), "the tests, not an app");
    }
}
