use std::fs;
use std::process::Command;

use super::*;

/// What's made says the version of `ffmpeg` it was made by, so another,
/// as after an upgrade, makes it again; one that can't be run has none.
#[test]
fn media_made_says_the_version_of_ffmpeg_it_was_made_by() {
    let said = Command::new("ffmpeg").arg("-version").output().unwrap();
    let said = String::from_utf8_lossy(&said.stdout);
    let line = said.lines().next().unwrap_or_default();
    assert!(line.starts_with("ffmpeg version"), "{said}");
    assert_eq!(ffmpeg_version(), line);
    let made = fs::read_to_string(clip().with_added_extension("made")).unwrap();
    assert!(made.starts_with(&format!("{line}: ")), "{made}");
}
