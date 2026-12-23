use std::fs;

use super::*;

const ID: &str = "02:00:00:00:00:02";

#[test]
fn a_tv_added_is_kept_in_the_folder_and_read_back() {
    let folder = Folder::for_test("airplay-hls-only");
    let hls_only = HlsOnly::load(&folder);
    assert!(!hls_only.contains(ID), "none kept yet");
    hls_only.add(ID);
    hls_only.add(ID);
    assert!(hls_only.contains(ID));
    assert!(!hls_only.contains("another"));

    let path = folder.file(FILE).unwrap();
    let kept: Vec<String> = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(kept, [ID]);
    let again = HlsOnly::load(&folder);
    assert!(again.contains(ID));
    assert!(!again.contains("another"));
}

/// A file it can't read is left out, and kept aside.
#[test]
fn a_broken_file_keeps_none_and_is_kept_aside() {
    let folder = Folder::for_test("airplay-hls-only-broken");
    let path = folder.file(FILE).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[ not json").unwrap();
    let hls_only = HlsOnly::load(&folder);
    assert!(!hls_only.contains(ID));
    hls_only.add(ID);
    assert!(HlsOnly::load(&folder).contains(ID));
    let aside = files::with_suffix(&path, ".bad");
    assert_eq!(fs::read(aside).unwrap(), b"[ not json");

    fs::write(&path, r#"{ "02:00:00:00:00:02": true }"#).unwrap();
    assert!(!HlsOnly::load(&folder).contains(ID));
}

#[test]
fn without_a_folder_they_are_kept_while_the_app_runs() {
    let hls_only = HlsOnly::load(&Folder::default());
    hls_only.add(ID);
    assert!(hls_only.contains(ID));
}
