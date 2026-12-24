use super::*;

#[test]
fn parses_stream_urls() {
    assert_eq!(
        Source::parse_url("  HTTPS://example.com/live/index.m3u8 "),
        Ok(Source::Url("https://example.com/live/index.m3u8".into()))
    );
    assert!(Source::parse_url("rtsp://10.0.0.2:554/stream1").is_ok());
    assert!(Source::parse_url("").is_err());
    assert!(Source::parse_url("example.com/video.mp4").is_err());
    assert!(Source::parse_url("file:///etc/passwd").is_err());
    assert!(Source::parse_url("https://").is_err());
    assert!(Source::parse_url("https://example.com/a b").is_err());
    // Nor what a decoder's thread can't be named after.
    assert!(Source::parse_url("https://example.com/a\0b").is_err());
    assert!(Source::parse_url("https://example.com/a\u{85}b").is_err());
}

#[test]
fn treats_arguments_as_files_unless_they_are_urls() {
    assert_eq!(
        Source::from_arg("movie.mkv".into()),
        Source::File("movie.mkv".into())
    );
    assert!(Source::from_arg("rtmp://example.com/app/key".into()).is_network());
}

#[test]
fn opens_file_urls_from_the_system() {
    assert_eq!(
        Source::from_open_url("file:///Users/me/My%20Movies/clip%231.mkv"),
        Some(Source::File("/Users/me/My Movies/clip#1.mkv".into()))
    );
    assert_eq!(
        Source::from_open_url("file://localhost/tmp/song.mp3"),
        Some(Source::File("/tmp/song.mp3".into()))
    );
    assert!(Source::from_open_url("https://example.com/live.m3u8").is_some_and(|s| s.is_network()));
    assert_eq!(Source::from_open_url("mailto:me@example.com"), None);
}

/// No file's path has a zero in it, so a URL with one names no file: what
/// an address with it names is a path, as any other that names no file.
#[test]
fn a_file_url_with_a_zero_in_it_names_no_file() {
    let url = "file:///tmp/a%00.mp4";
    assert_eq!(Source::from_open_url(url), None);
    assert_eq!(Source::addressed(url), Source::File(url.into()));
    assert_eq!(addressed(url), Path::new(url));
    // The name `a%00.mp4`, its percent sign written as one.
    assert_eq!(
        Source::from_open_url("file:///tmp/a%2500.mp4"),
        Some(Source::File("/tmp/a%00.mp4".into()))
    );
}

#[test]
fn finds_the_media_files_before_and_after_a_file_and_all_of_them() {
    let folder = crate::testing::test_folder("neighbors");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["a.mkv", "b.txt", "c.mp3", ".d.mp4", "e.MP4"] {
        std::fs::write(folder.join(name), b"").unwrap();
    }
    let neighbors = |name: &str| {
        let file = Source::File(folder.join(name));
        assert_eq!(file.folder(), Some(folder.as_path()));
        file.neighbors_among(&media_in(&folder))
    };
    assert_eq!(
        neighbors("c.mp3"),
        Neighbors {
            previous: Some(folder.join("a.mkv")),
            next: Some(folder.join("e.MP4")),
            next_episode: None,
            all: ["a.mkv", "c.mp3", "e.MP4"]
                .map(|name| folder.join(name))
                .into(),
        }
    );
    assert_eq!(neighbors("a.mkv").previous, None);
    assert_eq!(neighbors("e.MP4").next, None);
    // A file that isn't media still has the ones around it by name.
    assert_eq!(neighbors("b.txt").next, Some(folder.join("c.mp3")));
    let stream = Source::Url("https://example.com/live.m3u8".into());
    assert_eq!(stream.folder(), None);
    let none = stream.neighbors_among(&media_in(&folder));
    assert_eq!(none, Neighbors::default());
    // A bare name is in the folder Plays runs in, and so are those beside it.
    let bare = Source::File("b.mkv".into());
    assert_eq!(bare.folder(), Some(Path::new(".")));
    let beside = bare.neighbors_among(&["./a.mkv".into(), "./c.mkv".into()]);
    assert_eq!(beside.previous, Some("a.mkv".into()));
}

#[test]
fn lists_media_files_and_links_to_them_but_not_folders() {
    let folder = crate::testing::test_folder("media-in");
    std::fs::create_dir_all(folder.join("season.mkv")).unwrap();
    for name in ["b.mp4", "notes.txt"] {
        std::fs::write(folder.join(name), b"").unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(folder.join("b.mp4"), folder.join("a.mkv")).unwrap();
        std::os::unix::fs::symlink(folder.join("season.mkv"), folder.join("c.mkv")).unwrap();
        std::os::unix::fs::symlink(folder.join("gone.mp4"), folder.join("d.mp4")).unwrap();
    }
    let names: Vec<_> = media_in(&folder)
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let expected: &[&str] = if cfg!(unix) {
        &["a.mkv", "b.mp4"]
    } else {
        &["b.mp4"]
    };
    assert_eq!(names, expected);
}

#[test]
fn names_and_displays_urls_without_secrets() {
    let source =
        Source::Url("https://user:secret@cdn.example.com:8443/live/cam1.m3u8?token=abc".into());
    assert_eq!(source.name(), "cdn.example.com:8443/cam1.m3u8");
    assert_eq!(
        source.to_string(),
        "https://cdn.example.com:8443/live/cam1.m3u8"
    );
    assert_eq!(
        Source::Url("rtmp://example.com".into()).name(),
        "example.com"
    );
    assert_eq!(Source::File("/videos/clip.mp4".into()).name(), "clip.mp4");
}

#[test]
fn names_without_an_extension_only_what_has_one() {
    let short = |source: Source| source.name_without_extension();
    assert_eq!(
        short(Source::File("/videos/clip.final.mp4".into())).as_deref(),
        Some("clip.final"),
        "the last one goes"
    );
    assert_eq!(short(Source::File("/videos/README".into())), None);
    assert_eq!(short(Source::File("/videos/.hidden".into())), None);
    assert_eq!(
        short(Source::Url(
            "https://cdn.example.com:8443/live/cam1.m3u8?t=a.b".into()
        ))
        .as_deref(),
        Some("cdn.example.com:8443/cam1"),
    );
    assert_eq!(
        short(Source::Url("https://example.com/live/".into())),
        None,
        "its last part has none"
    );
    assert_eq!(
        short(Source::Url("rtmp://example.com".into())),
        None,
        "a host's dots aren't an extension"
    );
}

#[test]
fn finds_the_next_episode_by_its_number() {
    let next = |names: &[&str], file: &str| {
        let path = |name| Path::new("/tv").join(name);
        let folder: Vec<_> = names.iter().map(path).collect();
        Source::File(path(&file))
            .neighbors_among(&folder)
            .next_episode
            .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
    };
    // Unpadded, they aren't in order by name.
    let plain = ["1.mkv", "10.mkv", "2.mkv", "9.mkv"];
    assert_eq!(next(&plain, "1.mkv").as_deref(), Some("2.mkv"));
    assert_eq!(next(&plain, "9.mkv").as_deref(), Some("10.mkv"));
    assert_eq!(next(&plain, "10.mkv"), None, "the last");
    let padded = ["Show 01.mkv", "Show 02.mkv", "Show 09.mkv", "Show 10.mkv"];
    assert_eq!(next(&padded, "Show 01.mkv").as_deref(), Some("Show 02.mkv"));
    assert_eq!(next(&padded, "Show 09.mkv").as_deref(), Some("Show 10.mkv"));
    assert_eq!(
        next(&["Show 9.mkv", "Show 010.mkv"], "Show 9.mkv").as_deref(),
        Some("Show 010.mkv"),
        "padded apart"
    );
    let titled = ["Show - 01 - Pilot.mkv", "Show - 02 - The Return.mp4"];
    assert_eq!(
        next(&titled, "Show - 01 - Pilot.mkv").as_deref(),
        Some("Show - 02 - The Return.mp4")
    );
    let seasons = ["S01E01.mkv", "S01E02.mkv", "S02E01.mkv", "S02E02.mkv"];
    assert_eq!(next(&seasons, "S01E01.mkv").as_deref(), Some("S01E02.mkv"));
    assert_eq!(
        next(&seasons, "S01E02.mkv").as_deref(),
        Some("S02E01.mkv"),
        "past a season's last, the next's first"
    );
    let others = [
        "Movie.mkv",
        "Other 2.mkv",
        "Show 1.mkv",
        "Show 1 extras.mkv",
        "Show 11.mkv",
        "Show 3.mkv",
    ];
    assert_eq!(next(&others, "Show 1.mkv"), None);
    assert_eq!(next(&others, "Movie.mkv"), None, "no number");
    assert_eq!(next(&[], "Show 1.mkv"), None, "not looked through");
}

/// What opens a file again is its path, or, its name not UTF-8, what
/// names it whole, which opens it and not one like it; a stream's is its
/// URL as given.
#[cfg(unix)]
#[test]
fn what_opens_a_source_again_names_it_whole() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let plain = Source::File("/media/a b.mkv".into());
    assert_eq!(plain.address(), "/media/a b.mkv");
    for name in [b"/media/a\xff.mkv", b"/media/a\xfe.mkv"] {
        let file = Source::File(OsStr::from_bytes(name).into());
        assert_eq!(Source::from_open_url(&file.address()), Some(file));
    }
    let stream = Source::Url("https://user:pass@example.com/live.m3u8?k=1".into());
    assert_eq!(
        stream.address(),
        "https://user:pass@example.com/live.m3u8?k=1"
    );
}

/// A file and a stream are had again from their addresses; what is
/// neither a file's URL nor a stream's is a path.
#[cfg(unix)]
#[test]
fn an_address_names_its_file_or_stream_again() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let sources = [
        Source::File("/media/a b é%20.mkv".into()),
        Source::File(OsStr::from_bytes(b"/media/a\xff.mkv").into()),
        Source::Url("https://user:pass@example.com/live.m3u8?k=1#t".into()),
        Source::Url("rtsp://camera".into()),
    ];
    for source in sources {
        assert_eq!(Source::addressed(&source.address()), source);
    }
    for path in ["", "gopher://example.com/a.mkv", "https://", "/m/http://a"] {
        assert_eq!(Source::addressed(path), Source::File(path.into()));
    }
}

/// A path is named by itself; its name not UTF-8, by its `file://` URL,
/// which names it again whole, so two names alike but for such bytes are
/// named apart. Relative and not UTF-8, it's named as near as text comes,
/// and a URL that names no file here is taken for a path.
#[cfg(unix)]
#[test]
fn a_path_is_named_whole_whatever_its_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let plain = Path::new("/media/a b é%20.mkv");
    assert_eq!(address(plain), "/media/a b é%20.mkv");
    assert_eq!(addressed(&address(plain)), plain);
    let one = Path::new(OsStr::from_bytes(b"/media/a\xff.mkv"));
    let other = Path::new(OsStr::from_bytes(b"/media/a\xfe.mkv"));
    assert_eq!(address(one), "file:///media/a%FF.mkv");
    assert_ne!(address(one), address(other));
    for path in [one, other] {
        assert_eq!(addressed(&address(path)), path);
    }

    let relative = Path::new(OsStr::from_bytes(b"a\xff.mkv"));
    assert_eq!(address(relative), "a\u{fffd}.mkv");
    for url in ["https://example.com/a.mkv", "file://host/a.mkv"] {
        assert_eq!(addressed(url), Path::new(url), "{url}");
    }
}
