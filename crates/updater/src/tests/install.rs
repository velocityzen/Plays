use super::*;
use crate::support::Scratch;

/// `os`'s install for `exe`, with the environment's variables `env`.
fn found(os: Os, exe: &str, env: &[(&str, &str)]) -> std::result::Result<PathBuf, NotInstalled> {
    let env = |name: &str| {
        env.iter()
            .find(|(set, _)| *set == name)
            .map(|(_, value)| OsString::from(value))
    };
    Install::find(os, Path::new(exe), &env).map(|install| install.path)
}

#[test]
fn on_macos_the_install_is_the_app_bundle() {
    assert_eq!(
        found(Os::Mac, "/Applications/Plays.app/Contents/MacOS/plays", &[]),
        Ok("/Applications/Plays.app".into())
    );
    assert_eq!(
        found(
            Os::Mac,
            "/Users/me/Apps/Plays Beta.app/Contents/MacOS/plays",
            &[]
        ),
        Ok("/Users/me/Apps/Plays Beta.app".into())
    );
    for exe in [
        "/usr/local/bin/plays",
        "/Applications/Plays/Contents/MacOS/plays",
        "/Plays.app/Contents/plays",
    ] {
        assert_eq!(
            found(Os::Mac, exe, &[]),
            Err(NotInstalled::NotAnApp),
            "{exe}"
        );
    }
}

#[test]
fn on_macos_an_app_run_where_it_was_downloaded_isnt_updated() {
    let exe = "/private/var/folders/x/T/AppTranslocation/0A1B/d/Plays.app/Contents/MacOS/plays";
    assert_eq!(found(Os::Mac, exe, &[]), Err(NotInstalled::Translocated));
}

#[test]
fn on_linux_the_install_is_the_binary_or_its_appimage() {
    assert_eq!(
        found(Os::Linux, "/home/me/.local/bin/plays", &[]),
        Ok("/home/me/.local/bin/plays".into())
    );
    assert_eq!(
        found(Os::Linux, "/opt/plays/plays", &[]),
        Ok("/opt/plays/plays".into())
    );
    let appimage = [
        ("APPIMAGE", "/home/me/Apps/Plays.AppImage"),
        ("APPDIR", "/tmp/.mount_PlaysAb"),
    ];
    assert_eq!(
        found(Os::Linux, "/tmp/.mount_PlaysAb/usr/bin/plays", &appimage),
        Ok("/home/me/Apps/Plays.AppImage".into())
    );
}

#[test]
fn on_linux_an_appimage_plays_was_started_from_isnt_its_install() {
    let other = [
        ("APPIMAGE", "/home/me/Apps/Editor.AppImage"),
        ("APPDIR", "/tmp/.mount_EditorXy"),
    ];
    for env in [&other[..], &other[..1], &[other[0], ("APPDIR", "")]] {
        assert_eq!(
            found(Os::Linux, "/home/me/.local/bin/plays", env),
            Ok("/home/me/.local/bin/plays".into()),
            "{env:?}"
        );
    }
    // A mount whose name only starts like the one Plays runs from.
    assert_eq!(
        found(Os::Linux, "/tmp/.mount_EditorXyz/usr/bin/plays", &other),
        Ok("/tmp/.mount_EditorXyz/usr/bin/plays".into())
    );
    assert_eq!(
        found(Os::Linux, "/usr/bin/plays", &other),
        Err(NotInstalled::Managed("a package manager"))
    );
}

#[test]
fn on_linux_what_a_package_manager_installed_isnt_updated() {
    for exe in [
        "/usr/bin/plays",
        "/usr/local/bin/plays",
        "/nix/store/abc-plays/bin/plays",
        "/gnu/store/abc-plays/bin/plays",
    ] {
        assert_eq!(
            found(Os::Linux, exe, &[]),
            Err(NotInstalled::Managed("a package manager")),
            "{exe}"
        );
    }
    let exe = "/app/bin/plays";
    assert_eq!(
        found(Os::Linux, exe, &[("FLATPAK_ID", "app.plays")]),
        Err(NotInstalled::Managed("Flatpak"))
    );
    assert_eq!(
        found(Os::Linux, exe, &[("SNAP", "/snap/plays/1")]),
        Err(NotInstalled::Managed("Snap"))
    );
}

#[test]
fn on_windows_the_install_is_the_exe_unless_the_store_installed_it() {
    let exe = r"C:\Users\me\AppData\Local\Programs\Plays\plays.exe";
    assert_eq!(found(Os::Windows, exe, &[]), Ok(exe.into()));
    let store = r"C:\Program Files\WindowsApps\Plays_0.1.0_x64\plays.exe";
    assert_eq!(
        found(Os::Windows, store, &[]),
        Err(NotInstalled::Managed("the Microsoft Store"))
    );
}

#[test]
fn an_app_built_from_source_isnt_updated() {
    let scratch = Scratch::new();
    fs::write(scratch.join("Cargo.toml"), "[package]").unwrap();
    let debug = scratch.join("target/debug/plays");
    let bundle = scratch.join("target/release/bundle/osx/Plays.app/Contents/MacOS/plays");
    for os in [Os::Mac, Os::Linux, Os::Windows] {
        for exe in [&debug, &bundle] {
            assert_eq!(
                found(os, exe.to_str().unwrap(), &[]),
                Err(NotInstalled::BuiltFromSource),
                "{os:?} {exe:?}"
            );
        }
    }
    // A folder named target is just a folder, with no project beside it.
    fs::remove_file(scratch.join("Cargo.toml")).unwrap();
    assert_eq!(found(Os::Linux, debug.to_str().unwrap(), &[]), Ok(debug));
}

/// What an update leaves is beside the install, named for the user it's
/// this process runs as.
#[test]
fn leftovers_are_kept_beside_the_install_each_users_apart() {
    let install = Install::at("/Applications/Plays.app");
    let user = user();
    assert!(!user.is_empty());
    assert_eq!(
        install.staging(),
        Path::new(&format!("/Applications/.Plays.app.update-{user}"))
    );
    assert_eq!(
        install.old(),
        Path::new(&format!("/Applications/.Plays.app.old-{user}"))
    );
}

/// Another user's update, put together beside the same install, or the
/// install it moved aside, is left as it is by this one's cleaning up,
/// and by putting this one's together; this one's own leftovers go.
#[test]
fn another_users_update_is_left_be() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("Plays.app"));
    fs::create_dir_all(scratch.join("Plays.app")).unwrap();
    let theirs = [".Plays.app.update-other", ".Plays.app.old-other"];
    for name in theirs {
        fs::create_dir_all(scratch.join(name).join("Contents")).unwrap();
    }
    fs::create_dir_all(install.staging().join("Contents")).unwrap();
    fs::write(install.old(), "").unwrap();
    install.clean();
    assert_eq!(scratch.names(""), [theirs[1], theirs[0], "Plays.app"]);
    fs::create_dir_all(install.staging().join("Contents")).unwrap();
    fs::write(install.staging().join("Contents/version"), "0.2.0").unwrap();
    install.swap(&install.staging()).unwrap();
    assert_eq!(scratch.names(""), [theirs[1], theirs[0], "Plays.app"]);
}

#[test]
fn an_update_swaps_in_for_a_folder() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("Plays.app"));
    fs::create_dir_all(scratch.join("Plays.app/Contents")).unwrap();
    fs::write(scratch.join("Plays.app/Contents/version"), "0.1.0").unwrap();
    fs::create_dir_all(install.staging().join("Contents")).unwrap();
    fs::write(install.staging().join("Contents/version"), "0.2.0").unwrap();
    install.swap(&install.staging()).unwrap();
    assert_eq!(
        fs::read_to_string(scratch.join("Plays.app/Contents/version")).unwrap(),
        "0.2.0"
    );
    assert_eq!(scratch.names(""), ["Plays.app"]);
}

#[test]
fn an_update_swaps_in_for_a_binary() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("plays"));
    fs::write(scratch.join("plays"), "0.1.0").unwrap();
    fs::write(install.staging(), "0.2.0").unwrap();
    install.swap(&install.staging()).unwrap();
    assert_eq!(fs::read_to_string(scratch.join("plays")).unwrap(), "0.2.0");
    assert_eq!(scratch.names(""), ["plays"]);
}

#[test]
fn nothing_staged_swaps_nothing() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("plays"));
    fs::write(scratch.join("plays"), "0.1.0").unwrap();
    assert!(matches!(
        install.swap(&install.staging()),
        Err(Error::Update(_))
    ));
    assert_eq!(fs::read_to_string(scratch.join("plays")).unwrap(), "0.1.0");
}

/// Nor for what's aside, all there is of an install a swap cut short.
#[test]
fn nothing_installed_is_swapped_for_nothing() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("plays"));
    fs::write(install.staging(), "0.2.0").unwrap();
    fs::write(install.old(), "0.1.0").unwrap();
    assert!(install.swap(&install.staging()).is_err());
    let names = [".plays.old-", ".plays.update-"].map(|name| format!("{name}{}", user()));
    assert_eq!(scratch.names(""), names);
    assert_eq!(fs::read_to_string(install.old()).unwrap(), "0.1.0");
}

#[test]
fn an_update_moved_in_moves_the_install_aside_over_what_was_left() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("Plays.app"));
    fs::create_dir_all(scratch.join("Plays.app")).unwrap();
    fs::write(scratch.join("Plays.app/version"), "0.1.0").unwrap();
    fs::create_dir_all(install.old()).unwrap();
    fs::write(install.old().join("version"), "0.0.1").unwrap();
    fs::create_dir_all(install.staging()).unwrap();
    fs::write(install.staging().join("version"), "0.2.0").unwrap();
    swap_aside(&install.staging(), &install.path, &install.old()).unwrap();
    assert_eq!(
        fs::read_to_string(scratch.join("Plays.app/version")).unwrap(),
        "0.2.0"
    );
    assert_eq!(
        fs::read_to_string(install.old().join("version")).unwrap(),
        "0.1.0"
    );
    let old = format!(".Plays.app.old-{}", user());
    assert_eq!(scratch.names(""), [old.as_str(), "Plays.app"]);
}

#[test]
fn an_update_that_cant_move_in_puts_the_install_back() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("Plays.app"));
    fs::create_dir_all(scratch.join("Plays.app")).unwrap();
    fs::write(scratch.join("Plays.app/version"), "0.1.0").unwrap();
    assert!(swap_aside(&install.staging(), &install.path, &install.old()).is_err());
    assert_eq!(
        fs::read_to_string(scratch.join("Plays.app/version")).unwrap(),
        "0.1.0"
    );
    assert_eq!(scratch.names(""), ["Plays.app"]);
}

#[test]
fn an_install_moved_aside_by_a_swap_cut_short_is_put_back() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("Plays.app"));
    // Moved aside, and the update never moved in.
    fs::create_dir_all(install.old()).unwrap();
    fs::write(install.old().join("version"), "0.1.0").unwrap();
    fs::create_dir_all(install.staging()).unwrap();
    fs::write(install.staging().join("version"), "0.2.0").unwrap();
    install.clean();
    assert_eq!(
        fs::read_to_string(scratch.join("Plays.app/version")).unwrap(),
        "0.1.0"
    );
    assert_eq!(scratch.names(""), ["Plays.app"]);
}

#[cfg(unix)]
#[test]
fn an_app_run_by_a_link_is_found_where_the_link_goes() {
    let scratch = Scratch::new();
    let exe = scratch.join("Plays.app/Contents/MacOS/plays");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, "").unwrap();
    let link = scratch.join("plays");
    std::os::unix::fs::symlink(&exe, &link).unwrap();
    let none = |_: &str| None;
    assert_eq!(
        Install::find(Os::Mac, &link, &none),
        Err(NotInstalled::NotAnApp),
        "the link's in no app"
    );
    let app = fs::canonicalize(scratch.join("Plays.app")).unwrap();
    assert_eq!(Install::of(Os::Mac, &link, &none), Ok(Install::at(app)));
    assert_eq!(
        Install::of(Os::Mac, &scratch.join("gone"), &none),
        Err(NotInstalled::NoExecutable)
    );
}

#[test]
fn clean_takes_the_leftovers_and_leaves_the_install() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("Plays.app"));
    fs::create_dir_all(scratch.join("Plays.app")).unwrap();
    fs::create_dir_all(install.staging().join("Contents")).unwrap();
    fs::write(install.old(), "").unwrap();
    install.clean();
    assert_eq!(scratch.names(""), ["Plays.app"]);
    // And with none, does nothing.
    install.clean();
    assert_eq!(scratch.names(""), ["Plays.app"]);
}

#[test]
fn a_folder_that_can_be_written_to_is_left_as_it_was() {
    let scratch = Scratch::new();
    let install = Install::at(scratch.join("plays"));
    install.check_writable().unwrap();
    assert!(scratch.names("").is_empty());
}

#[cfg(unix)]
#[test]
fn a_folder_that_cant_be_written_to_says_so() {
    use std::os::unix::fs::PermissionsExt;

    use crate::support::permissions_hold_here;

    if !permissions_hold_here() {
        return;
    }
    let scratch = Scratch::new();
    fs::create_dir(scratch.join("bin")).unwrap();
    fs::set_permissions(scratch.join("bin"), fs::Permissions::from_mode(0o555)).unwrap();
    let install = Install::at(scratch.join("bin/plays"));
    assert!(
        matches!(install.check_writable(), Err(Error::Permission(folder)) if folder == scratch.join("bin"))
    );
}

/// What's at the name its file would take, a link to another file as
/// anyone who can write there could put, is left as it is, and another
/// name taken.
#[cfg(unix)]
#[test]
fn a_folder_is_written_to_without_following_a_link() {
    let scratch = Scratch::new();
    let kept = scratch.join("kept");
    fs::write(&kept, b"what's kept").unwrap();
    std::os::unix::fs::symlink(&kept, scratch.join(".plays.taken")).unwrap();
    let install = Install::at(scratch.join("plays"));
    let mut names = [".taken", ".free"].into_iter().map(String::from);
    install
        .check_writable_as(|| names.next().unwrap_or_default())
        .unwrap();
    assert_eq!(fs::read(&kept).unwrap(), b"what's kept");
    assert_eq!(scratch.names(""), [".plays.taken", "kept"]);
    // A name always taken, a few tries, then it says so.
    let tried = std::cell::Cell::new(0);
    let taken = install.check_writable_as(|| {
        tried.set(tried.get() + 1);
        ".taken".into()
    });
    assert!(matches!(taken, Err(Error::Io(err)) if err.kind() == io::ErrorKind::AlreadyExists));
    assert_eq!(tried.get(), 4);
    assert_eq!(fs::read(&kept).unwrap(), b"what's kept");
}

#[test]
fn its_files_name_is_new_each_time() {
    // Many within the clock's least step.
    let names: std::collections::HashSet<String> = (0..1000).map(|_| probe_name()).collect();
    assert_eq!(names.len(), 1000);
}
