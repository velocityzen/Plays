use std::fs;

use gpui::TestAppContext;

use super::*;

#[gpui::test]
fn it_keeps_the_latest_few_once_each(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for n in 0..10 {
            COMMANDS.note(&format!("test.c{n}"), cx);
        }
        let kept: Vec<String> = (2..10).rev().map(|n| format!("test.c{n}")).collect();
        assert_eq!(COMMANDS.list(cx), kept);
        assert_eq!(kept.len(), COMMANDS.kept);
        COMMANDS.note("test.c5", cx);
        let listed = COMMANDS.list(cx);
        assert_eq!(listed[0], "test.c5");
        assert_eq!(
            listed.iter().filter(|id| *id == "test.c5").count(),
            1,
            "once"
        );
        assert_eq!(listed.len(), COMMANDS.kept);
    });
}

#[gpui::test]
fn a_file_is_noted_by_its_full_path(cx: &mut TestAppContext) {
    cx.update(|cx| {
        note_file(Path::new("clip.mp4"), cx);
        let full = std::env::current_dir().unwrap().join("clip.mp4");
        assert_eq!(FILES.list(cx), [full.to_string_lossy()]);
    });
}

/// A file whose name isn't UTF-8 is noted by what opens it again whole,
/// and two such names apart.
#[cfg(unix)]
#[gpui::test]
fn a_file_whose_name_isnt_utf8_is_noted_whole(cx: &mut TestAppContext) {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let one = Path::new(OsStr::from_bytes(b"/media/a\xff.mkv"));
    let other = Path::new(OsStr::from_bytes(b"/media/a\xfe.mkv"));
    cx.update(|cx| {
        note_file(one, cx);
        note_file(other, cx);
        let noted = FILES.list(cx);
        assert_eq!(noted, ["file:///media/a%FE.mkv", "file:///media/a%FF.mkv"]);
        let opened: Vec<_> = noted
            .iter()
            .map(|file| media::source::addressed(file))
            .collect();
        assert_eq!(opened, [other, one]);
    });
}

#[gpui::test]
fn each_list_is_kept_apart_in_its_own_file_and_cleared_alone(cx: &mut TestAppContext) {
    let folder = Folder::for_test("recents-apart");
    cx.update(|cx| {
        cx.set_global(folder.clone());
        COMMANDS.note("app.about", cx);
        FILES.note("/media/a.mkv", cx);
        FILES.note("/media/b.mkv", cx);
        assert_eq!(COMMANDS.list(cx), ["app.about"]);
        assert_eq!(FILES.list(cx), ["/media/b.mkv", "/media/a.mkv"]);
        assert!(
            !folder.file(FILES.file).unwrap().exists(),
            "written off the UI thread"
        );
    });
    cx.run_until_parked();
    #[cfg(unix)]
    for list in [&COMMANDS, &FILES] {
        let path = folder.file(list.file).unwrap();
        assert_eq!(files::mode(&path), 0o600, "the user's alone");
    }
    cx.update(|cx| {
        forget(cx);
        assert_eq!(
            FILES.list(cx),
            ["/media/b.mkv", "/media/a.mkv"],
            "read again"
        );
        FILES.clear(cx);
        assert!(FILES.list(cx).is_empty());
        assert_eq!(COMMANDS.list(cx), ["app.about"], "the other kept");
    });
    cx.run_until_parked();
    cx.update(|cx| {
        forget(cx);
        assert!(FILES.list(cx).is_empty(), "cleared in its file too");
    });
}

/// The files list read from `bytes` in its file, and what was kept beside it.
fn read_from(name: &str, bytes: &[u8], cx: &mut TestAppContext) -> (Vec<String>, Option<Vec<u8>>) {
    let folder = Folder::for_test(name);
    let path = folder.file(FILES.file).unwrap();
    files::write_whole(&path, bytes).unwrap();
    let list = cx.update(|cx| {
        cx.set_global(folder.clone());
        forget(cx);
        FILES.list(cx)
    });
    (list, fs::read(files::with_suffix(&path, ".bad")).ok())
}

#[gpui::test]
fn a_list_is_read_and_nothing_kept_aside(cx: &mut TestAppContext) {
    let bytes = br#"["/media/b.mkv", "/media/a.mkv"]"#;
    let (list, aside) = read_from("recents-good", bytes, cx);
    assert_eq!(list, ["/media/b.mkv", "/media/a.mkv"]);
    assert_eq!(aside, None);
}

#[gpui::test]
fn a_list_half_written_is_kept_aside(cx: &mut TestAppContext) {
    let bytes = br#"["/media/b.mkv", "/med"#;
    let (list, aside) = read_from("recents-half", bytes, cx);
    assert!(list.is_empty());
    assert_eq!(aside.as_deref(), Some(&bytes[..]));
}

#[gpui::test]
fn a_list_not_all_utf8_is_read_as_near_as_it_can_be_and_kept_aside(cx: &mut TestAppContext) {
    let bytes = b"[\"/media/b\xff.mkv\"]";
    let (list, aside) = read_from("recents-not-utf8", bytes, cx);
    assert_eq!(list, ["/media/b\u{fffd}.mkv"]);
    assert_eq!(aside.as_deref(), Some(&bytes[..]));
}

#[cfg(unix)]
#[gpui::test]
fn a_list_that_cant_be_read_is_moved_aside_not_saved_over(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    if !files::permissions_hold_here() {
        return;
    }
    let folder = Folder::for_test("recents-unreadable");
    let path = folder.file(FILES.file).unwrap();
    let bytes = br#"["/media/a.mkv"]"#;
    files::write_whole(&path, bytes).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    cx.update(|cx| {
        cx.set_global(folder.clone());
        forget(cx);
        assert!(FILES.list(cx).is_empty());
        FILES.note("/media/b.mkv", cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        forget(cx);
        assert_eq!(FILES.list(cx), ["/media/b.mkv"]);
    });
    let aside = files::with_suffix(&path, ".bad");
    fs::set_permissions(&aside, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read(aside).unwrap(), bytes);
}
