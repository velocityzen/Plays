use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;

use file_types::format_of;

use super::*;
use crate::files::test_folder;
use crate::testing::fixture;

fn format(extension: &str) -> &'static Format {
    format_of(extension).unwrap()
}

/// A stand-in for `pluginkit` in `folder`, and an app with an extension for
/// each format but WAVE. As the real one, it says nothing about an extension
/// that it does not know.
fn stand_in(folder: &Path) -> PluginKit {
    let program = folder.join("pluginkit");
    let extensions = folder.join("PlugIns");
    fs::create_dir_all(&extensions).unwrap();
    symlink(fixture("pluginkit"), &program).unwrap();
    for (format, _) in macos::followed() {
        if format.extension() != "wav" {
            let name = format!("PlaysPreview-{}.appex", format.extension());
            fs::create_dir(extensions.join(name)).unwrap();
        }
    }
    PluginKit {
        program,
        extensions,
    }
}

#[test]
fn an_extension_is_made_known_and_then_switched() {
    let folder = test_folder("previews-switch");
    let kit = stand_in(&folder);
    assert_eq!(kit.switch(format("flac"), false), Ok(()));
    assert_eq!(kit.switch(format("flac"), true), Ok(()));
    let calls = fs::read_to_string(folder.join("calls")).unwrap();
    let calls: Vec<_> = calls.lines().take(3).collect();
    let path = kit.extensions.join("PlaysPreview-flac.appex");
    assert_eq!(
        calls,
        [
            &format!("-a {}", path.display()),
            "-e ignore -i com.2dubs.plays.preview.flac",
            "-m -i com.2dubs.plays.preview.flac",
        ]
    );
}

#[test]
fn an_extension_that_cannot_be_switched_says_why() {
    let folder = test_folder("previews-refused");
    let mut kit = stand_in(&folder);
    let missing = Err("the app does not have it".to_owned());
    assert_eq!(kit.switch(format("wav"), true), missing);

    fs::write(folder.join("ignores"), "").unwrap();
    let unchanged = Err("macOS did not change it".to_owned());
    assert_eq!(kit.switch(format("flac"), true), unchanged);
    assert_eq!(kit.switch(format("flac"), false), unchanged);

    fs::write(folder.join("refuses"), "").unwrap();
    let refused = Err("pluginkit failed: match: Connection invalid".to_owned());
    assert_eq!(kit.switch(format("flac"), true), refused);

    kit.program = folder.join("gone");
    let gone = kit.switch(format("flac"), true).unwrap_err();
    assert!(gone.starts_with("can't run pluginkit: "), "{gone}");
}

/// Follows with Plays as the default player of `plays`, and returns what it
/// switches, without those in `stuck`.
fn followed(path: &Path, plays: &[&str], stuck: &[&str]) -> Vec<(&'static str, bool)> {
    let switched = RefCell::new(Vec::new());
    let switch = |format: &Format, on| {
        if stuck.contains(&format.extension()) {
            return Err("stuck".to_owned());
        }
        switched.borrow_mut().push((format.extension(), on));
        Ok(())
    };
    follow(path, |format| plays.contains(&format.extension()), switch);
    switched.into_inner()
}

#[test]
fn the_previews_are_on_only_for_what_plays_opens() {
    let path = test_folder("previews-follow").join(FILE);
    let first = followed(&path, &["flac", "mp3"], &[]);
    assert_eq!(first.len(), macos::followed().len());
    for (extension, on) in first {
        assert_eq!(on, ["flac", "mp3"].contains(&extension), "{extension}");
    }
    // Then only a change of the default player switches one. A choice in System
    // Settings stays.
    assert_eq!(followed(&path, &["flac", "mp3"], &[]), []);
    let changed = followed(&path, &["flac", "wav"], &[]);
    assert_eq!(changed, [("mp3", false), ("wav", true)]);
}

#[test]
fn a_preview_that_could_not_follow_does_so_the_next_time() {
    let path = test_folder("previews-stuck").join(FILE);
    let first = followed(&path, &["flac"], &["flac", "wav"]);
    assert_eq!(first.len(), macos::followed().len() - 2);
    let second = followed(&path, &["flac"], &[]);
    assert_eq!(second, [("flac", true), ("wav", false)]);
}

#[test]
fn a_damaged_file_of_the_states_switches_each_preview_again() {
    let path = test_folder("previews-damaged").join(FILE);
    followed(&path, &["flac"], &[]);
    fs::write(&path, "{\"flac\": tr").unwrap();
    let again = followed(&path, &["flac"], &[]);
    assert_eq!(again.len(), macos::followed().len());
    assert_eq!(followed(&path, &["flac"], &[]), []);
}
