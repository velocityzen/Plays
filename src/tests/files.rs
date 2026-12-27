use std::io::Read;
use std::sync::mpsc;
use std::thread;

use gpui::TestAppContext;

use super::*;

#[test]
fn a_tests_folder_goes_as_the_test_ends_whether_it_passed_or_failed() {
    for fails in [false, true] {
        let (sent, made) = mpsc::channel();
        // A test of its own, on a thread of its own as each test is.
        let ended = thread::spawn(move || {
            let folder = Folder::for_test("gone");
            let left = folder.file("left.json").unwrap();
            write_whole(&left, b"{}").unwrap();
            // Named for the test again, it's empty again.
            let folder = Folder::for_test("gone");
            assert!(!left.exists(), "what was left there is gone");
            let path = folder.file("settings.json").unwrap();
            write_whole(&path, b"{}").unwrap();
            sent.send(path).unwrap();
            assert!(!fails, "the test failed");
        })
        .join();
        assert_eq!(ended.is_err(), fails);
        let path = made.recv().unwrap();
        let folder = path.parent().unwrap();
        assert!(folder.starts_with(std::env::temp_dir().join("plays-tests")));
        assert!(!folder.exists(), "{} is left", folder.display());
    }
}

#[test]
fn a_path_shows_the_home_folder_as_a_tilde() {
    let home = Some(Path::new("/home/me"));
    assert_eq!(
        shown_from(Path::new("/home/me/Movies/a.mkv"), home),
        "~/Movies/a.mkv"
    );
    assert_eq!(shown_from(Path::new("/home/me"), home), "~");
    assert_eq!(
        shown_from(Path::new("/home/meg/a.mkv"), home),
        "/home/meg/a.mkv"
    );
    assert_eq!(shown_from(Path::new("/media/a.mkv"), None), "/media/a.mkv");
}

#[test]
fn a_path_is_made_full_from_the_home_folder_or_where_this_runs() {
    let home = Some(Path::new("/home/me"));
    let here = std::env::current_dir().unwrap();
    for (given, full) in [
        ("~/Movies/a.mkv", PathBuf::from("/home/me/Movies/a.mkv")),
        ("~", PathBuf::from("/home/me")),
        ("/media/a.mkv", PathBuf::from("/media/a.mkv")),
        ("Movies/a.mkv", here.join("Movies/a.mkv")),
        // Another's home, as shells write it, isn't looked up.
        ("~meg/a.mkv", here.join("~meg/a.mkv")),
    ] {
        assert_eq!(full_from(Path::new(given), home), full, "{given}");
    }
    let given = Path::new("~/a.mkv");
    assert_eq!(full_from(given, None), here.join(given), "no home");
    let shown = shown_from(&full_from(Path::new("~/Movies"), home), home);
    assert_eq!(shown, "~/Movies", "shown as given");
}

#[test]
fn a_file_is_replaced_whole_and_never_written_over() {
    let folder = test_folder("files");
    let path = folder.join("settings.json");
    write_whole(&path, b"{ \"old\": true }").unwrap();
    // What was there, as a reader that opened it before sees it.
    let mut before = fs::File::open(&path).unwrap();
    write_whole(&path, b"{ \"new\": true }").unwrap();
    let mut seen = String::new();
    before.read_to_string(&mut seen).unwrap();
    assert_eq!(seen, "{ \"old\": true }", "written over where it was");
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"new\": true }");
    let left: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["settings.json"], "nothing else left beside it");
}

/// Each write goes first beside the file, hidden, under a name of its own:
/// writers of one file at once, as two Plays may be, each write it whole,
/// none failing for another's, and leave nothing else beside it.
#[test]
fn writers_of_one_file_at_once_each_write_it_whole() {
    let folder = test_folder("files-at-once");
    let path = folder.join("settings.json");
    let one = beside(&path);
    let other = beside(&path);
    assert_ne!(one, other);
    for named in [&one, &other] {
        assert_eq!(named.parent(), Some(folder.as_path()));
        let name = named.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(".settings.json."), "{name}");
        assert!(name.ends_with(".tmp"), "{name}");
    }

    let written: Vec<Vec<u8>> = (0..6_u8).map(|n| vec![b'a' + n; 64 * 1024]).collect();
    let writers: Vec<_> = written
        .iter()
        .cloned()
        .map(|contents| {
            let path = path.clone();
            thread::spawn(move || (0..8).map(|_| write_whole(&path, &contents)).collect())
        })
        .collect();
    for writer in writers {
        let wrote: io::Result<Vec<()>> = writer.join().unwrap();
        wrote.unwrap();
    }
    assert!(written.contains(&fs::read(&path).unwrap()), "one whole");
    let left: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["settings.json"], "nothing else left beside it");
}

/// A file kept elsewhere and linked to, as dotfiles are, is written
/// where it's kept, the link left as it is; a link naming nothing is
/// written over, as there's nothing to write through to.
#[cfg(unix)]
#[test]
fn a_link_is_written_through_and_stays_a_link() {
    let folder = test_folder("files-link");
    let kept = folder.join("dotfiles").join("settings.json");
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    fs::write(&kept, "{}").unwrap();
    let path = folder.join("plays").join("settings.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&kept, &path).unwrap();
    write_whole(&path, b"{ \"new\": true }").unwrap();
    assert!(
        fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&kept).unwrap(), "{ \"new\": true }");
    for folder in [kept.parent().unwrap(), path.parent().unwrap()] {
        assert_eq!(
            fs::read_dir(folder).unwrap().count(),
            1,
            "nothing left beside"
        );
    }

    let nowhere = folder.join("plays").join("progress.json");
    std::os::unix::fs::symlink(folder.join("gone.json"), &nowhere).unwrap();
    write_whole(&nowhere, b"{}").unwrap();
    assert!(fs::symlink_metadata(&nowhere).unwrap().is_file());
    assert_eq!(fs::read(&nowhere).unwrap(), b"{}");
    assert!(!folder.join("gone.json").exists());
}

/// `work` on a thread of its own, the test going on once it's begun.
fn begun(work: impl FnOnce() + Send + 'static) -> thread::JoinHandle<()> {
    let (began, begins) = mpsc::channel();
    let working = thread::spawn(move || {
        began.send(()).unwrap();
        work();
    });
    begins.recv().unwrap();
    working
}

/// The latest contents waiting are written after a write under way, of
/// older ones, not before it, to be written over.
#[test]
fn a_file_is_written_after_a_write_under_way() {
    let path = test_folder("files-after").join("progress.json");
    let writer = Writer::default();
    let under_way = writer.0.writing.lock();
    let new = Pending::Write(b"new".to_vec());
    writer.0.files.lock().insert(path.clone(), new);
    let writing = begun({
        let writer = writer.clone();
        move || writer.write()
    });
    write_whole(&path, b"old").unwrap();
    drop(under_way);
    writing.join().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}

/// A file written now is written after a write under way, of older
/// contents, not before it, to be written over, and in place of what was
/// waiting.
#[test]
fn a_file_written_now_is_written_after_a_write_under_way() {
    let path = test_folder("files-now").join("settings.json");
    let writer = Writer::default();
    let waiting = Pending::Write(b"waiting".to_vec());
    writer.0.files.lock().insert(path.clone(), waiting);
    let under_way = writer.0.writing.lock();
    let writing = begun({
        let (writer, path) = (writer.clone(), path.clone());
        move || writer.write_now(path, b"new".to_vec())
    });
    write_whole(&path, b"old").unwrap();
    drop(under_way);
    writing.join().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    assert!(writer.0.files.lock().is_empty(), "nothing left waiting");
}

/// A file removed while it's being written goes once it's written, not
/// before, to be put back.
#[test]
fn a_file_is_removed_after_a_write_under_way() {
    let path = test_folder("files-remove").join("progress.json");
    let writer = Writer::default();
    let under_way = writer.0.writing.lock();
    writer.0.files.lock().insert(path.clone(), Pending::Remove);
    let removing = begun({
        let writer = writer.clone();
        move || writer.write()
    });
    write_whole(&path, b"old").unwrap();
    drop(under_way);
    removing.join().unwrap();
    assert!(!path.exists());
}

#[gpui::test]
fn whats_last_to_be_done_to_a_file_is_done_off_the_ui_thread(cx: &mut gpui::TestAppContext) {
    let path = test_folder("files-soon").join("progress.json");
    let contents = || fs::read_to_string(&path).ok();
    cx.update(|cx| {
        write_soon(path.clone(), b"old".to_vec(), cx);
        assert_eq!(contents(), None, "not on the UI thread");
    });
    cx.run_until_parked();
    assert_eq!(contents().as_deref(), Some("old"));
    cx.update(|cx| {
        write_soon(path.clone(), b"new".to_vec(), cx);
        remove_soon(path.clone(), cx);
        assert!(path.exists(), "not on the UI thread");
    });
    cx.run_until_parked();
    assert_eq!(contents(), None, "removed, not written");
    cx.update(|cx| {
        remove_soon(path.clone(), cx);
        write_soon(path.clone(), b"again".to_vec(), cx);
    });
    cx.run_until_parked();
    assert_eq!(contents().as_deref(), Some("again"), "written, not removed");
}

#[gpui::test]
fn as_the_app_quits_whats_waiting_is_written_and_whats_saved_after_at_once(
    cx: &mut gpui::TestAppContext,
) {
    let path = test_folder("files-quit").join("window.json");
    let contents = || fs::read_to_string(&path).ok();
    cx.update(|cx| write_soon(path.clone(), b"waiting".to_vec(), cx));
    cx.update(|cx| cx.shutdown());
    assert_eq!(contents().as_deref(), Some("waiting"));
    cx.update(|cx| {
        write_soon(path.clone(), b"after".to_vec(), cx);
        assert_eq!(contents().as_deref(), Some("after"), "at once");
        remove_soon(path.clone(), cx);
        assert_eq!(contents(), None, "at once");
    });
}

/// A file the app writes is its owner's alone, though one left beside it
/// by a crash, or the file as it was before, was readable by all, and it
/// reads back as written.
#[cfg(unix)]
#[test]
fn an_apps_file_is_its_owners_alone_though_what_was_there_was_not() {
    use std::os::unix::fs::PermissionsExt;

    let folder = test_folder("private");
    let path = folder.join("airplay.json");
    let readable_by_all = |path: &Path| {
        fs::write(path, b"").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    };
    fs::create_dir_all(&folder).unwrap();
    let left = folder.join(".airplay.json.1.2.tmp");
    readable_by_all(&left);
    write_by_way_of(&path, &left, b"{}").unwrap();
    assert_eq!(mode(&path), 0o600, "left beside it");
    assert_eq!(fs::read(&path).unwrap(), b"{}");
    assert!(!left.exists());

    let path = folder.join("progress.json");
    readable_by_all(&path);
    write_whole(&path, b"{ \"new\": true }").unwrap();
    assert_eq!(mode(&path), 0o600, "as it was before");
    assert_eq!(fs::read(&path).unwrap(), b"{ \"new\": true }");
}

/// What's saved soon, off the UI thread, is its owner's alone too, the
/// file as it was before readable by all.
#[cfg(unix)]
#[gpui::test]
fn an_apps_file_saved_soon_is_its_owners_alone(cx: &mut gpui::TestAppContext) {
    use std::os::unix::fs::PermissionsExt;

    let path = test_folder("private-soon").join("recents.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"[]").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    cx.update(|cx| write_soon(path.clone(), b"[\"/media/a.mkv\"]".to_vec(), cx));
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), b"[\"/media/a.mkv\"]");
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn an_apps_file_is_read_whole_and_none_is_there_till_one_is_written() {
    let folder = test_folder("read-or-set-aside");
    let path = folder.join("settings.json");
    assert_eq!(read_or_set_aside(&path), None);
    assert!(!with_suffix(&path, ".bad").exists(), "nothing set aside");
    write_whole(&path, b"{}").unwrap();
    assert_eq!(read_or_set_aside(&path).as_deref(), Some(&b"{}"[..]));
    assert!(!with_suffix(&path, ".bad").exists(), "nothing set aside");
}

#[test]
fn what_cant_be_read_is_moved_aside_for_what_is_saved_in_its_place() {
    let folder = test_folder("set-aside");
    let path = folder.join("settings.json");
    fs::create_dir_all(path.join("inside")).unwrap();
    assert_eq!(read_or_set_aside(&path), None);
    assert!(!path.exists(), "moved");
    assert!(with_suffix(&path, ".bad").join("inside").is_dir(), "kept");
    write_whole(&path, b"{}").unwrap();
    assert_eq!(read_or_set_aside(&path).as_deref(), Some(&b"{}"[..]));
}

/// A file of the user's is replaced whole, by one with its permissions, and
/// a link to it stays a link. One new is as any new file is.
#[cfg(unix)]
#[test]
fn a_users_file_is_replaced_and_keeps_its_permissions() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    let folder = test_folder("theirs");
    fs::create_dir_all(&folder).unwrap();
    let (path, link) = (folder.join("films.m3u8"), folder.join("link.m3u8"));
    let any = folder.join("any");
    fs::write(&any, b"").unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    write_theirs(&path, b"one").unwrap();
    assert_eq!(
        (fs::read(&path).unwrap(), mode(&path)),
        (b"one".to_vec(), mode(&any))
    );

    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("films.m3u8", &link).unwrap();
    let before = fs::metadata(&path).unwrap().ino();
    write_theirs(&link, b"two").unwrap();
    assert_eq!(
        (fs::read(&path).unwrap(), mode(&path)),
        (b"two".to_vec(), 0o640)
    );
    assert_ne!(fs::metadata(&path).unwrap().ino(), before, "another file");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());

    // A link to a file not there yet makes that.
    fs::remove_file(&path).unwrap();
    write_theirs(&link, b"three").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"three");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(
        fs::read_dir(&folder).unwrap().count(),
        3,
        "nothing left beside"
    );
}

/// As with a full disk: here the file written is open only to be read.
#[test]
fn a_users_file_that_cant_be_written_whole_is_as_it_was() {
    let folder = test_folder("theirs-failing");
    fs::create_dir_all(&folder).unwrap();
    let (path, beside) = (folder.join("films.m3u8"), folder.join("beside"));
    fs::write(&path, b"one").unwrap();
    fs::write(&beside, b"").unwrap();
    let file = File::open(&beside).unwrap();
    assert!(replace(&path, &beside, file, b"two").is_err());
    assert_eq!(fs::read(&path).unwrap(), b"one");
    assert!(!beside.exists());

    let nowhere = folder.join("gone").join("films.m3u8");
    assert_eq!(
        write_theirs(&nowhere, b"two").unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

/// A file its user made read-only isn't replaced; one in a folder they can't
/// write in is written as it is.
#[cfg(unix)]
#[test]
fn a_users_file_is_written_only_where_they_may() {
    use std::os::unix::fs::PermissionsExt;
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("theirs-permissions");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("films.m3u8");
    let set = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode));
    fs::write(&path, b"one").unwrap();
    set(&path, 0o444).unwrap();
    assert_eq!(
        write_theirs(&path, b"two").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read(&path).unwrap(), b"one");

    set(&path, 0o644).unwrap();
    set(&folder, 0o555).unwrap();
    let written = write_theirs(&path, b"two");
    set(&folder, 0o755).unwrap();
    written.unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two");
}

/// Whole as JSON, or not all there, not JSON, or of something else.
#[test]
fn a_damaged_json_file_is_nothing_and_kept_aside() {
    let path = test_folder("read-json").join("list.json");
    let aside = with_suffix(&path, ".bad");
    assert!(read_json::<Vec<u32>>(&path).is_empty());
    write_whole(&path, b"[1, 2]").unwrap();
    assert_eq!(read_json::<Vec<u32>>(&path), [1, 2]);
    assert!(!aside.exists(), "nothing wrong with it");
    for damaged in [&b"[1, 2"[..], b"", b"[\"\xff\"]", b"{\"a\": 1}"] {
        write_whole(&path, damaged).unwrap();
        assert!(read_json::<Vec<u32>>(&path).is_empty());
        assert_eq!(fs::read(&aside).unwrap(), damaged);
    }
}

#[cfg(unix)]
#[test]
fn a_file_this_process_cant_read_is_moved_aside() {
    use std::os::unix::fs::PermissionsExt;
    if !permissions_hold_here() {
        return;
    }
    let folder = test_folder("set-aside-unreadable");
    let path = folder.join("settings.json");
    write_whole(&path, b"{ \"master_volume\": 0.5 }").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(read_or_set_aside(&path), None);
    assert!(!path.exists(), "moved");
    let aside = with_suffix(&path, ".bad");
    fs::set_permissions(&aside, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read(&aside).unwrap(), b"{ \"master_volume\": 0.5 }");
}

#[test]
fn what_isnt_taken_whole_is_kept_beside_its_file() {
    let folder = test_folder("keep-aside");
    let path = folder.join("settings.json");
    write_whole(&path, b"{}").unwrap();
    keep_aside(&path, b"{ \xff", "it isn't all UTF-8");
    let aside = with_suffix(&path, ".bad");
    assert_eq!(fs::read(&aside).unwrap(), b"{ \xff");
    assert_eq!(fs::read(&path).unwrap(), b"{}", "the file left as it is");
    #[cfg(unix)]
    assert_eq!(mode(&aside), 0o600, "its owner's alone");
}

/// A folder of a test's own, there and empty.
fn made_folder(name: &str) -> PathBuf {
    let folder = test_folder(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// What's in `folder`, hidden or not.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[gpui::test]
fn a_new_file_has_its_name_once_it_is_whole(cx: &mut TestAppContext) {
    let folder = made_folder("new-file");
    let path = folder.join("clip.mp4");
    for (contents, before) in [("new", None), ("newer", Some("new"))] {
        let new = cx.update(|cx| NewFile::new(path.clone(), cx));
        assert_eq!(fs::read_to_string(&path).ok().as_deref(), before);
        let mut file = new.create().unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        assert_eq!(
            fs::read_to_string(&path).ok().as_deref(),
            before,
            "as it was, till the new one is whole"
        );
        drop(file);
        new.finish().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        assert_eq!(names_in(&folder), ["clip.mp4"], "nothing beside it");
    }
}

#[gpui::test]
fn a_new_file_that_is_not_finished_leaves_nothing(cx: &mut TestAppContext) {
    let folder = made_folder("new-file-dropped");
    let path = folder.join("clip.mp4");
    let half = |cx: &mut TestAppContext| {
        let new = cx.update(|cx| NewFile::new(path.clone(), cx));
        let mut file = new.create().unwrap();
        file.write_all(b"half").unwrap();
        assert_eq!(names_in(&folder).len(), 1 + usize::from(path.exists()));
        new
    };
    drop(half(cx));
    assert_eq!(names_in(&folder), Vec::<String>::new());

    fs::write(&path, "before").unwrap();
    drop(half(cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "before");
    assert_eq!(names_in(&folder), ["clip.mp4"]);

    // The app quits while a thread writes it.
    let new = half(cx);
    cx.update(write_waiting);
    assert_eq!(names_in(&folder), ["clip.mp4"]);
    assert!(new.finish().is_err(), "it's gone");
    assert_eq!(fs::read_to_string(&path).unwrap(), "before");
    // One begun later isn't written at all.
    let late = cx.update(|cx| NewFile::new(folder.join("late.mp4"), cx));
    assert!(late.create().is_err());
    assert_eq!(names_in(&folder), ["clip.mp4"]);
}

/// A folder's file that the app may write, in a folder where it may write
/// nothing else, is written where it is.
#[cfg(unix)]
#[gpui::test]
fn a_new_file_is_written_only_where_it_can_be(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;

    if !permissions_hold_here() {
        return;
    }
    let folder = made_folder("new-file-refused");
    let (theirs, locked) = (folder.join("theirs.mp4"), folder.join("locked.mp4"));
    fs::write(&theirs, "before").unwrap();
    fs::write(&locked, "before").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
    let new = |path: &Path| cx.update(|cx| NewFile::new(path.to_owned(), cx));

    let refused = new(&locked).create().unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);

    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    let refused = new(&folder.join("new.mp4")).create().map(drop);
    let whole = new(&theirs);
    let written = whole
        .create()
        .and_then(|mut file| file.write_all(b"after"))
        .and_then(|()| whole.finish());
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    written.unwrap();
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "after");
    assert_eq!(fs::read_to_string(&locked).unwrap(), "before");
    assert_eq!(names_in(&folder), ["locked.mp4", "theirs.mp4"]);
}

/// A link's file is replaced, and the link stays.
#[cfg(unix)]
#[gpui::test]
fn a_new_file_goes_where_a_link_says(cx: &mut TestAppContext) {
    let folder = made_folder("new-file-link");
    let (file, link) = (folder.join("file.mp4"), folder.join("link.mp4"));
    fs::write(&file, "before").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(is_same(&file, &link) && !is_same(&file, &folder.join("none.mp4")));
    let new = cx.update(|cx| NewFile::new(link.clone(), cx));
    new.create().unwrap().write_all(b"after").unwrap();
    new.finish().unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), file);
    assert_eq!(fs::read_to_string(&file).unwrap(), "after");
}
