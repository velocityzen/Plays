//! The audio engine names no window: what only the app's windows can do,
//! it asks of them through `Windows`, which the app sets.

use std::fs;
use std::path::Path;

use crate::testing::sources::{named, sources};

/// What of the crate the audio engine names: the casting it pairs and
/// plays through, the hooks every module's tests share, the media it
/// plays and the settings it follows.
const NAMES: [&str; 4] = ["cast", "hooks", "media", "settings"];

#[test]
fn nothing_in_src_audio_but_its_tests_names_more_than_it_plays_by() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/audio"),
        &mut files,
    );
    assert!(files.iter().any(|file| file.ends_with("audio/speakers.rs")));
    assert!(
        !files
            .iter()
            .any(|file| file.ends_with("audio/tests/audio.rs"))
    );
    let mut naming = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for name in named(&text) {
            if !NAMES.contains(&name) {
                naming.push(format!("{}: crate::{name}", file.display()));
            }
        }
    }
    assert!(naming.is_empty(), "{naming:#?}");
}
