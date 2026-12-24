use std::path::{Component, Path, PathBuf};

use hegel::TestCase;
use hegel::generators::{self as gs, Generator};
use url::Url;

use super::*;

/// A name a playlist might list: any text on one line, nothing to trim,
/// and not a comment.
#[hegel::composite]
fn name(tc: &TestCase) -> String {
    tc.draw(
        gs::text()
            .min_size(1)
            .max_size(30)
            .map(|text| text.replace(['\n', '\r'], " ").trim().to_owned())
            .filter(|name: &String| !name.is_empty() && !name.starts_with('#')),
    )
}

#[hegel::test]
fn any_text_lists_trimmed_entries_or_is_a_stream(tc: TestCase) {
    let text = tc.draw(gs::text());
    if let Some(listed) = entries(&text) {
        for entry in listed {
            assert!(!entry.is_empty());
            assert_eq!(entry.trim(), entry);
            assert!(!entry.contains('\n'));
        }
    }
}

#[hegel::test]
fn any_bytes_read_as_text(tc: TestCase) {
    let bytes = tc.draw(gs::binary());
    let read = text(&bytes);
    if let Ok(utf8) = std::str::from_utf8(&bytes)
        && encoding_rs::Encoding::for_bom(&bytes).is_none()
    {
        assert_eq!(read, utf8);
    }
}

#[hegel::test]
fn an_m3u_lists_what_was_written_in_it(tc: TestCase) {
    let names = tc.draw(gs::vecs(name()).max_size(8));
    let mut text = String::from("#EXTM3U\r\n");
    for name in &names {
        text.push_str("#EXTINF:-1,A title\r\n");
        text.push_str(name);
        text.push_str("\r\n");
    }
    assert_eq!(entries(&text).unwrap(), names);
}

/// A `.pls` lists its files by number, whatever order they're written
/// in and however `File` is cased, some numbers left out: the first
/// written of any number given twice.
#[hegel::test]
fn a_pls_lists_what_was_written_in_it_by_number(tc: TestCase) {
    let numbers = gs::integers::<u64>().min_value(1).max_value(12);
    let names = tc.draw(gs::vecs(hegel::tuples!(numbers, name())).max_size(8));
    // In any order.
    let mut order: Vec<usize> = (0..names.len()).collect();
    for at in (1..order.len()).rev() {
        order.swap(at, tc.draw(gs::integers::<usize>().max_value(at)));
    }
    let mut lines = Vec::new();
    let mut expected: Vec<(u64, &str)> = Vec::new();
    for &at in &order {
        let (number, name) = &names[at];
        let key = tc.draw(gs::sampled_from(vec!["File", "file", "FILE", "fIlE"]));
        lines.push(format!("{key}{number}={name}"));
        lines.push(format!("Title{number}=A title"));
        if expected.iter().all(|(listed, _)| listed != number) {
            expected.push((*number, name));
        }
    }
    expected.sort_by_key(|(number, _)| *number);
    let text = format!(
        "[playlist]\n{}\nNumberOfEntries={}\n",
        lines.join("\n"),
        names.len()
    );
    let expected: Vec<&str> = expected.into_iter().map(|(_, name)| name).collect();
    assert_eq!(entries(&text).unwrap(), expected, "{text}");
}

/// A list with an HLS tag in it, anywhere, is a stream to play, not a
/// list of streams.
#[hegel::test]
fn an_hls_playlist_is_a_stream_not_a_list(tc: TestCase) {
    let names = tc.draw(gs::vecs(name()).max_size(8));
    let mut lines: Vec<String> = names.clone();
    let tag = tc.draw(gs::sampled_from(vec![
        "#EXT-X-VERSION:3",
        "#EXT-X-TARGETDURATION:10",
        "#EXT-X-STREAM-INF:BANDWIDTH=1280000",
        "#EXT-X-ENDLIST",
    ]));
    let at = tc.draw(gs::integers::<usize>().max_value(lines.len()));
    lines.insert(at, tag.to_owned());
    if tc.draw(gs::booleans()) {
        lines.insert(0, "#EXTM3U".to_owned());
    }
    assert_eq!(entries(&lines.join("\r\n")), None);
}

#[hegel::test]
fn any_entry_names_a_source_or_nothing_from_anywhere(tc: TestCase) {
    let entry = tc.draw(hegel::one_of!(
        gs::text(),
        gs::text().map(|path| format!("file://{path}")),
        gs::from_regex("(file://)?/?([a-z/]|%[0-9A-F]{2}|\\x00){0,8}").fullmatch(true)
    ));
    if let Some(Source::File(path)) = resolve(&entry, &Base::Folder(Path::new("/lists"))) {
        assert!(path.is_absolute(), "{path:?}");
        assert!(!path.to_string_lossy().contains('\0'), "{path:?}");
    }
    let base = Url::parse("https://radio.example/lists/all.m3u").unwrap();
    match resolve(&entry, &Base::Url(&base)) {
        Some(Source::Url(url)) => assert!(Source::parse_url(&url).is_ok(), "{url}"),
        // No file here from a playlist from the network.
        Some(Source::File(path)) => panic!("{path:?}"),
        None => {}
    }
}

/// A file's name: any text but a folder's separator or NUL, `.` or `..`,
/// and no playlist's, which would be read in turn.
#[hegel::composite]
fn file_name(tc: &TestCase) -> String {
    tc.draw(gs::text().min_size(1).max_size(40).filter(|name: &String| {
        !name.contains(['/', '\0'])
            && name != "."
            && name != ".."
            && !is_playlist_file(Path::new(name))
    }))
}

/// Files anywhere near the folder a playlist's saved in, whatever they're
/// called, and streams, written and read back, are the files and streams
/// they were.
#[hegel::test(test_cases = 60)]
fn what_s_written_is_read_back_as_it_was(tc: TestCase) {
    let dir = crate::testing::test_folder("playlist-round-trip");
    let lists = dir.join("lists");
    // In its folder, one in it, and one beside it.
    let folders = [lists.clone(), lists.join("in"), dir.join("beside")];
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(5));
    let mut sources = Vec::new();
    for _ in 0..count {
        if tc.draw(gs::booleans()) {
            let host = tc.draw(gs::from_regex("[a-z]{1,8}"));
            let rest = tc.draw(gs::from_regex("[ -~]{0,20}"));
            if let Ok(stream) = Source::parse_url(&format!("https://{host}.example/{rest}")) {
                sources.push(stream);
            }
            continue;
        }
        let folder = &folders[tc.draw(gs::integers::<usize>().max_value(2))];
        let path = folder.join(tc.draw(file_name()));
        if path == folders[1] || std::fs::create_dir_all(folder).is_err() {
            continue;
        }
        if std::fs::write(&path, b"").is_ok() {
            sources.push(Source::File(path));
        }
    }
    std::fs::create_dir_all(&lists).unwrap();
    let list = lists.join("saved.m3u8");
    std::fs::write(&list, written(&sources, &lists)).unwrap();
    assert_eq!(read(&list).unwrap(), sources);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Any path made whole has no `.` in it, nor `..` after a folder, and is
/// whole already.
#[hegel::test]
fn a_path_made_whole_is_whole(tc: TestCase) {
    let parts = tc.draw(gs::vecs(gs::sampled_from(vec![".", "..", "a", "b c", ""])).max_size(8));
    let path = PathBuf::from(format!("/{}", parts.join("/")));
    let whole = lexical(&path);
    assert!(whole.is_absolute(), "{whole:?}");
    assert!(
        whole
            .components()
            .all(|part| !matches!(part, Component::CurDir | Component::ParentDir)),
        "{whole:?}"
    );
    assert_eq!(lexical(&whole), whole);
}
