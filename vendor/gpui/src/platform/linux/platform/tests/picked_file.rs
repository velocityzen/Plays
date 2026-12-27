//! Plays: the files picked in the desktop portal's file picker, as paths.

use std::path::Path;

use super::*;

fn picked(uri: &str) -> Option<PathBuf> {
    picked_file(&ashpd::Uri::parse(uri).unwrap())
}

#[test]
fn a_picked_file_has_its_name_as_written() {
    assert_eq!(
        picked("file:///home/me/My%20film%20%231%20%E2%80%93%20caf%C3%A9.mkv").as_deref(),
        Some(Path::new("/home/me/My film #1 – café.mkv"))
    );
}

#[test]
fn what_is_not_a_file_here_is_not_picked() {
    for uri in [
        "https://example.com/film.mkv",
        "trash:///film.mkv",
        "file://another-computer/film.mkv",
        "film.mkv:",
    ] {
        assert_eq!(picked(uri), None, "{uri}");
    }
}
