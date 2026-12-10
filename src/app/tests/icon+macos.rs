use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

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

#[test]
fn a_color_picked_is_kept_on_the_bundle_and_pink_takes_it_off() {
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
fn bundles_given_icons_from_threads_at_once_each_get_theirs() {
    let gone = files::test_folder("icon-at-once-gone").join("Plays.app");
    let bundles = (0..8).map(|each| Some(app(&format!("icon-at-once-{each}"))));
    let (send, giving) = mpsc::channel();
    for (each, bundle) in bundles.chain([None]).enumerate() {
        let (send, gone) = (send.clone(), gone.clone());
        thread::spawn(move || {
            let bundle = bundle.unwrap_or(gone);
            let picture = picture();
            let changes: Vec<_> = (0..40)
                .map(|time| {
                    let image = (time % 2 == 0).then_some(&*picture);
                    keep(&bundle, image, Moment::Picked)
                })
                .collect();
            send.send((each, changes, has_own(&bundle))).unwrap();
        });
    }
    // Left to themselves, they'd as soon wait on each other for ever.
    let by = Instant::now() + Duration::from_secs(60);
    let mut given: Vec<_> = (0..9)
        .map(|_| (giving.recv_timeout(by - Instant::now())).expect("all given in time"))
        .collect();
    given.sort_by_key(|(each, ..)| *each);
    let (_, said, made) = given.pop().unwrap();
    for (each, changes, own) in given {
        assert!(
            changes.iter().all(|it| *it == Ok(true)),
            "{each}: {changes:?}"
        );
        assert!(!own, "{each}: Pink last, its own taken off");
    }
    // One that isn't there is said so each time, as the others get theirs.
    assert!(said.iter().step_by(2).all(Result::is_err), "{said:?}");
    assert!(said.iter().skip(1).step_by(2).all(|it| *it == Ok(false)));
    assert!(!made && !gone.exists(), "nothing made");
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
