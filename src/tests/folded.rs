use std::fs;

use gpui::TestAppContext;

use super::*;

/// A group folded is folded in every window of its kind, not another's;
/// opened, it's open again. Each is kept in the file, written off the UI
/// thread, and read again on the next launch.
#[gpui::test]
fn a_group_folded_is_kept_for_its_kind_of_window(cx: &mut TestAppContext) {
    let folder = Folder::for_test("folded-kept");
    cx.update(|cx| {
        cx.set_global(folder.clone());
        assert!(!CONSOLE.folded("Video", cx), "none folded at first");
        CONSOLE.fold("Video", false, cx);
        CONSOLE.fold("Audio", false, cx);
        TELEMETRY.fold("Process", false, cx);
        assert!(CONSOLE.folded("Video", cx));
        assert!(!TELEMETRY.folded("Video", cx), "the console's alone");
        assert!(!CONSOLE.folded("Process", cx), "the telemetry's alone");
        assert!(
            !folder.file(FILE).unwrap().exists(),
            "written off the UI thread"
        );
    });
    cx.run_until_parked();
    let path = folder.file(FILE).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({"console": ["Audio", "Video"], "telemetry": ["Process"]})
    );
    #[cfg(unix)]
    assert_eq!(files::mode(&path), 0o600, "the user's alone");

    cx.update(|cx| {
        forget(cx);
        assert!(CONSOLE.folded("Video", cx), "read again");
        assert!(TELEMETRY.folded("Process", cx));
        CONSOLE.fold("Video", true, cx);
        assert!(!CONSOLE.folded("Video", cx));
        assert!(CONSOLE.folded("Audio", cx), "the other kept");
        TELEMETRY.fold("Process", true, cx);
    });
    cx.run_until_parked();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({"console": ["Audio"]}),
        "a kind with none folded is left out"
    );
}

/// Folding a group folded, or opening one open, changes nothing and
/// writes nothing.
#[gpui::test]
fn folding_a_group_as_it_is_changes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::for_test("folded-as-is");
    let path = folder.file(FILE).unwrap();
    cx.update(|cx| {
        cx.set_global(folder.clone());
        CONSOLE.fold("Video", true, cx);
    });
    cx.run_until_parked();
    assert!(!path.exists(), "nothing to keep");
    cx.update(|cx| CONSOLE.fold("Video", false, cx));
    cx.run_until_parked();
    fs::remove_file(&path).unwrap();
    cx.update(|cx| CONSOLE.fold("Video", false, cx));
    cx.run_until_parked();
    assert!(!path.exists(), "folded already");
}

/// What's folded read from `bytes` in the file: whether the console's
/// Video group is, and what was kept beside the file.
fn read_from(name: &str, bytes: &[u8], cx: &mut TestAppContext) -> (bool, Option<Vec<u8>>) {
    let folder = Folder::for_test(name);
    let path = folder.file(FILE).unwrap();
    files::write_whole(&path, bytes).unwrap();
    let folded = cx.update(|cx| {
        cx.set_global(folder.clone());
        forget(cx);
        CONSOLE.folded("Video", cx)
    });
    (folded, fs::read(files::with_suffix(&path, ".bad")).ok())
}

#[gpui::test]
fn a_file_is_read_and_nothing_kept_aside(cx: &mut TestAppContext) {
    let (folded, aside) = read_from("folded-good", br#"{"console": ["Video"]}"#, cx);
    assert!(folded);
    assert_eq!(aside, None);
}

#[gpui::test]
fn a_file_half_written_is_kept_aside_and_nothing_folded(cx: &mut TestAppContext) {
    let bytes = br#"{"console": ["Vid"#;
    let (folded, aside) = read_from("folded-half", bytes, cx);
    assert!(!folded);
    assert_eq!(aside.as_deref(), Some(&bytes[..]));
}

#[gpui::test]
fn a_file_of_something_else_is_kept_aside(cx: &mut TestAppContext) {
    let bytes = br#"["Video"]"#;
    let (folded, aside) = read_from("folded-else", bytes, cx);
    assert!(!folded);
    assert_eq!(aside.as_deref(), Some(&bytes[..]));
}

#[gpui::test]
fn a_file_not_all_utf8_is_read_as_near_as_it_can_be_and_kept_aside(cx: &mut TestAppContext) {
    let bytes = b"{\"console\": [\"Video\", \"Au\xffdio\"]}";
    let (folded, aside) = read_from("folded-not-utf8", bytes, cx);
    assert!(folded);
    assert_eq!(aside.as_deref(), Some(&bytes[..]));
}
