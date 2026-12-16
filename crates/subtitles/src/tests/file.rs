use std::fs;

use super::*;

/// A folder of the test's own, emptied first.
fn folder(test: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("subtitles-file-{test}-{}", std::process::id()));
    fs::remove_dir_all(&folder).ok();
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_file_no_longer_than_the_most_is_read_whole_and_one_longer_is_refused() {
    let folder = folder("most");
    let path = folder.join("cues.vtt");
    fs::write(&path, "WEBVTT\n").unwrap();
    assert_eq!(read_at_most(&path, 7).unwrap(), b"WEBVTT\n");
    let refused = read_at_most(&path, 6).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::FileTooLarge);
    assert_eq!(refused.to_string(), "it's longer than 1 MB");
    assert_eq!(read(&path).unwrap(), b"WEBVTT\n");
    assert_eq!(
        read(&folder.join("none.vtt")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    fs::remove_dir_all(folder).unwrap();
}

/// A file far longer than one of subtitles, as one with nothing written
/// but its length, is refused, said why, with none of it held.
#[test]
fn a_file_longer_than_subtitles_are_is_refused_and_its_start_alone_read() {
    let folder = folder("longer");
    let path = folder.join("cues.ttml");
    let file = fs::File::create(&path).unwrap();
    file.set_len(MAX_BYTES + 1).unwrap();
    drop(file);
    let refused = read(&path).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::FileTooLarge);
    assert_eq!(refused.to_string(), "it's longer than 64 MB");
    assert_eq!(start(&path).unwrap().len() as u64, START_BYTES);
    fs::write(&path, "<tt/>").unwrap();
    assert_eq!(start(&path).unwrap(), b"<tt/>", "one shorter: all of it");
    fs::remove_dir_all(folder).unwrap();
}
