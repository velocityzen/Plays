use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::files::{permissions_hold_here, test_folder};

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
        destinations: vec![
            folder.join("Applications"),
            folder.join("Home Applications"),
        ],
        trash: trash_here,
    }
}

/// What's in `folder`, by name, what's hidden too.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// `From.app` in `folder` carried to `To.app` there, by way of a copy beside
/// it.
fn carried(folder: &Path) -> io::Result<()> {
    let to = folder.join("To.app");
    carry(
        &folder.join("From.app"),
        &folder.join("Beside.app"),
        |app| fs::rename(app, &to),
    )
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
    let to = moving.move_app().unwrap();
    assert_eq!(to, folder.join("Applications/Plays.app"));
    is_app(&to);
    assert!(!folder.join("Downloads/Plays.app").exists(), "nothing left");
}

#[test]
fn plays_moves_to_the_home_folders_applications_where_the_other_cant_be_written_to() {
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("moving-home");
    let moving = downloaded(&folder);
    read_only(&folder.join("Applications"));
    let to = moving.move_app().unwrap();
    assert_eq!(to, folder.join("Home Applications/Plays.app"));
    is_app(&to);
}

#[test]
fn plays_moves_to_the_home_folders_applications_where_the_other_cant_be_made() {
    let folder = test_folder("moving-home-made");
    let moving = downloaded(&folder);
    fs::write(folder.join("Applications"), b"no folder").unwrap();
    let to = moving.move_app().unwrap();
    assert_eq!(to, folder.join("Home Applications/Plays.app"));
    is_app(&to);
}

#[test]
fn plays_moves_nowhere_where_no_applications_can_be_written_to() {
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("moving-nowhere");
    let moving = downloaded(&folder);
    for into in &moving.destinations {
        read_only(into);
    }
    let err = moving.move_app().unwrap_err();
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
    assert!(moving.move_app().is_err(), "kept, as it can't go");
    assert!(there.join("older").exists());
    is_app(&moving.from);
    assert_eq!(names(&folder.join("Applications")), ["Plays.app"]);

    moving.trash = trash_here;
    is_app(&moving.move_app().unwrap());
    assert!(folder.join("Trash/Plays.app/older").exists());
    assert_eq!(names(&folder.join("Applications")), ["Plays.app"]);
}

/// A Plays that can't leave where it was downloaded to doesn't send the one
/// already in Applications to the Trash, which would leave none there.
#[test]
fn a_plays_already_in_applications_stays_where_another_cant_be_moved_there() {
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("moving-replaces-not");
    let moving = downloaded(&folder);
    let there = folder.join("Applications/Plays.app");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("older"), b"").unwrap();
    read_only(&folder.join("Downloads"));
    let moved = moving.move_app();
    fs::set_permissions(folder.join("Downloads"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(moved.is_err());
    assert!(there.join("older").exists(), "the one there");
    assert!(!folder.join("Trash").exists());
    is_app(&moving.from);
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
    carried(&folder).unwrap();
    is_app(&folder.join("To.app"));
    assert_eq!(names(&folder), ["To.app"], "nothing left");
}

#[test]
fn an_app_on_another_disk_that_cant_be_put_in_place_is_kept() {
    let folder = test_folder("moving-carried-back");
    app(&folder.join("From.app"));
    let carried = carry(
        &folder.join("From.app"),
        &folder.join("Beside.app"),
        |app| {
            is_app(app);
            no_trash(app)
        },
    );
    assert!(carried.is_err());
    assert_eq!(names(&folder), ["From.app"], "no copy left");
    is_app(&folder.join("From.app"));
}

#[test]
fn an_app_on_a_disk_that_cant_be_written_to_is_copied_and_left() {
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("moving-carried-left");
    app(&folder.join("From.app"));
    writable_folders(&folder.join("From.app"), false);
    let carried = carried(&folder);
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
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("moving-carried-not");
    app(&folder.join("From.app"));
    let icon = folder.join("From.app/Contents/Resources/icon");
    fs::set_permissions(&icon, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(carried(&folder).is_err());
    assert_eq!(names(&folder), ["From.app"], "no part of it");
    assert!(
        folder.join("From.app/Contents/MacOS/plays").exists(),
        "kept"
    );
}

#[test]
fn an_app_with_no_name_isnt_moved() {
    let moving = Moving {
        from: PathBuf::from("/"),
        destinations: vec![test_folder("moving-unnamed")],
        trash: no_trash,
    };
    assert_eq!(
        moving.move_app().unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

#[cfg(target_os = "macos")]
#[path = "moving+macos.rs"]
mod macos;
