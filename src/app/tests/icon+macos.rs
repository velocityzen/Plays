use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_foundation::NSString;

use super::*;
use crate::files;

#[test]
fn plays_runs_from_an_app_bundle_only_as_macos_lays_one_out() {
    let bundle = |exe: &str| bundle_of(Path::new(exe));
    assert_eq!(
        bundle("/Applications/Plays.app/Contents/MacOS/plays"),
        Some(PathBuf::from("/Applications/Plays.app"))
    );
    assert_eq!(
        bundle("/Users/ann/Desktop/Plays 2.app/Contents/MacOS/plays"),
        Some(PathBuf::from("/Users/ann/Desktop/Plays 2.app"))
    );
    for elsewhere in [
        "/Users/ann/plays/target/release/plays",
        "/Applications/Plays.app/Contents/Resources/plays",
        "/Applications/Plays.app/Stuff/MacOS/plays",
        "/Applications/Plays/Contents/MacOS/plays",
        "Contents/MacOS/plays",
        "plays",
    ] {
        assert_eq!(bundle(elsewhere), None, "{elsewhere}");
    }
}

#[test]
fn each_color_but_pink_is_an_icon_of_the_bundles_by_its_name() {
    assert_eq!(icon_name(IconColor::Pink), None, "the bundle's own");
    assert_eq!(icon_name(IconColor::Blue).as_deref(), Some("AppIconBlue"));
    assert_eq!(icon_name(IconColor::White).as_deref(), Some("AppIconWhite"));
    let mut names: Vec<String> = ICON_COLORS
        .iter()
        .filter_map(|&(c, _)| icon_name(c))
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), ICON_COLORS.len() - 1);
}

/// A picture to give a bundle: the generic app icon, as a program that
/// isn't bundled has.
fn picture() -> Retained<NSImage> {
    NSImage::imageNamed(&NSString::from_str("NSApplicationIcon")).expect("the generic icon")
}

/// A stand-in app bundle, `name` in a folder of the test's own.
fn app(name: &str) -> PathBuf {
    let bundle = files::test_folder(name).join("Plays.app");
    fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    bundle
}

/// Set in a process that runs one test alone.
const ALONE: &str = "PLAYS_TEST_ALONE";

/// Runs the test `name` of these as a process of its own: this test
/// binary, running only it. True once it passed there; false where this
/// is that process, to run it. macOS writes the icon file locked, closes
/// it, and opens it again, and a process another test starts in between
/// keeps it locked: macOS then doesn't change the icon.
fn ran_alone(name: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return false;
    }
    let tests = module_path!().split_once("::").unwrap().1;
    let ran = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--quiet", &format!("{tests}::{name}")])
        .env(ALONE, "")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(ran.status.success(), "{said}");
    assert!(
        said.contains(" 1 passed;"),
        "ran no test named {name}: {said}"
    );
    true
}

#[test]
#[should_panic(expected = "ran no test named no_such_test")]
fn a_test_run_alone_that_isnt_there_fails() {
    ran_alone("no_such_test");
}

#[test]
fn a_color_picked_is_kept_on_the_bundle_and_pink_takes_it_off() {
    if ran_alone("a_color_picked_is_kept_on_the_bundle_and_pink_takes_it_off") {
        return;
    }
    let bundle = app("icon-picked");
    let picture = picture();
    assert!(!has_own(&bundle));

    assert_eq!(keep(&bundle, Some(&picture), Moment::Picked), Ok(true));
    assert!(has_own(&bundle), "as Get Info gives it one");
    assert_eq!(
        keep(&bundle, Some(&picture), Moment::Picked),
        Ok(true),
        "another"
    );
    assert!(has_own(&bundle));

    assert_eq!(keep(&bundle, None, Moment::Picked), Ok(true));
    assert!(!has_own(&bundle), "Pink: its own taken off");
    assert_eq!(
        keep(&bundle, None, Moment::Picked),
        Ok(false),
        "none to take off"
    );
    assert!(bundle.join("Contents/MacOS").is_dir(), "the rest left be");
}

#[test]
fn as_plays_starts_the_bundle_gets_one_back_only_where_it_has_none() {
    if ran_alone("as_plays_starts_the_bundle_gets_one_back_only_where_it_has_none") {
        return;
    }
    let bundle = app("icon-launch");
    let picture = picture();

    // An update leaves it none.
    assert_eq!(keep(&bundle, Some(&picture), Moment::Launch), Ok(true));
    assert!(has_own(&bundle));
    assert_eq!(
        keep(&bundle, Some(&picture), Moment::Launch),
        Ok(false),
        "kept"
    );
    assert!(has_own(&bundle));

    // Pink, with one given by hand: left be.
    assert_eq!(keep(&bundle, None, Moment::Launch), Ok(false));
    assert!(has_own(&bundle));
}

#[test]
fn a_bundle_that_isnt_there_is_said_so() {
    let gone = files::test_folder("icon-gone").join("Plays.app");
    assert!(keep(&gone, Some(&picture()), Moment::Picked).is_err());
    assert!(!gone.exists(), "nothing made");
    assert_eq!(
        keep(&gone, None, Moment::Picked),
        Ok(false),
        "none to take off"
    );
}
