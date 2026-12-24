use std::fs;
use std::path::{Path, PathBuf};

use url::Url;

use super::*;
use crate::testing::http;
use crate::testing::test_folder;

fn file(path: &str) -> Source {
    Source::File(PathBuf::from(path))
}

fn stream(url: &str) -> Source {
    Source::Url(url.to_owned())
}

#[test]
fn names_m3u_and_pls_files_in_any_case() {
    for name in ["a.m3u", "a.M3U8", "a.pls", "a.PLS"] {
        assert!(is_playlist_file(Path::new(name)), "{name}");
    }
    for name in ["a.mp3", "m3u", "a.m3u.mp4"] {
        assert!(!is_playlist_file(Path::new(name)), "{name}");
    }
}

#[test]
fn reads_only_m3u_and_pls_urls_over_http() {
    assert!(is_playlist_url("http://radio.example/listen.pls"));
    assert!(is_playlist_url("https://radio.example/a/B.M3U?token=1"));
    assert!(!is_playlist_url("https://cdn.example/live/index.m3u8"));
    assert!(!is_playlist_url("rtmp://radio.example/listen.pls"));
    assert!(!is_playlist_url("http://radio.example/listen.pls.mp3"));
}

#[test]
fn m3u_lists_its_lines_but_comments_and_blanks() {
    let text = "#EXTM3U\r\n\
        #EXTINF:123,Artist - Title\r\n\
        one.mp3\r\n\
        \r\n\
        \t  two folder/two.flac  \r\n\
        # a comment\r\n\
        http://radio.example/stream\r\n";
    assert_eq!(
        entries(text).unwrap(),
        [
            "one.mp3",
            "two folder/two.flac",
            "http://radio.example/stream"
        ]
    );
    assert_eq!(entries("").unwrap(), Vec::<String>::new());
}

#[test]
fn an_hls_playlist_lists_nothing_as_it_s_a_stream() {
    let media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nsegment0.ts\n";
    assert_eq!(entries(media), None);
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow/index.m3u8\n";
    assert_eq!(entries(master), None);
}

#[test]
fn pls_lists_its_files_by_number() {
    let text = "\u{feff}[playlist]\n\
        NumberOfEntries=3\n\
        File2=second.mp3\n\
        Title2=Second\n\
        file10 = tenth.mp3\n\
        File1=http://radio.example:8000/\n\
        Length1=-1\n\
        File1=again.mp3\n\
        File=none.mp3\n\
        File3=\n\
        Version=2\n";
    assert_eq!(
        entries(text.trim_start_matches('\u{feff}')).unwrap(),
        ["http://radio.example:8000/", "second.mp3", "tenth.mp3"]
    );
    assert_eq!(
        entries("[Playlist]\nFile1=a.mp3\n").unwrap(),
        ["a.mp3"],
        "in any case"
    );
}

#[test]
fn text_is_read_as_its_mark_says_else_utf8_else_as_it_looks() {
    assert_eq!(text("é.mp3".as_bytes()), "é.mp3");
    assert_eq!(text(b"\xef\xbb\xbf\xc3\xa9.mp3"), "é.mp3");
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain("é.mp3".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(text(&utf16), "é.mp3");
    // Windows-1252, as older players wrote .m3u files.
    assert_eq!(
        text(b"Caf\xe9 de la Gare - Chanson fran\xe7aise.mp3"),
        "Café de la Gare - Chanson française.mp3"
    );
}

#[test]
fn entries_name_files_from_the_playlist_s_folder() {
    let folder = Base::Folder(Path::new("/music/lists"));
    assert_eq!(resolve("a.mp3", &folder), Some(file("/music/lists/a.mp3")));
    assert_eq!(
        resolve("../albums/b.flac", &folder),
        Some(file("/music/albums/b.flac")),
        "as the file it is"
    );
    assert_eq!(
        resolve("./c/../../../../d.flac", &folder),
        Some(file("/d.flac")),
        "no higher than the root"
    );
    assert_eq!(resolve("/else/c.mp3", &folder), Some(file("/else/c.mp3")));
    assert_eq!(
        resolve("file:///else/d%20e.mp3", &folder),
        Some(file("/else/d e.mp3"))
    );
    assert_eq!(
        resolve("FILE:///else/f.mp3", &folder),
        Some(file("/else/f.mp3"))
    );
    assert_eq!(
        resolve("https://radio.example/live", &folder),
        Some(stream("https://radio.example/live"))
    );
    assert_eq!(resolve("gopher://radio.example/", &folder), None);
}

/// No file's path has a zero in it: an entry with one is left out, as
/// others Plays can't open are, however it's written.
#[test]
fn an_entry_with_a_zero_in_it_is_left_out() {
    let folder = Base::Folder(Path::new("/music"));
    for entry in ["a\0.mp3", "/else/a\0.mp3", "file:///else/a%00.mp3"] {
        assert_eq!(resolve(entry, &folder), None, "{entry:?}");
    }
    // A name with a percent sign in it, written so.
    assert_eq!(
        resolve("file:///else/a%2500.mp3", &folder),
        Some(file("/else/a%00.mp3"))
    );

    let folder = crate::testing::test_folder("playlist-zero");
    std::fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list.m3u");
    std::fs::write(&list, "/a.mp3\nfile:///b%00.mp3\nc\0.mp3\n/d.mp3\n").unwrap();
    assert_eq!(read(&list).unwrap(), [file("/a.mp3"), file("/d.mp3")]);
}

#[cfg(not(windows))]
#[test]
fn windows_paths_name_files_here_but_for_their_drives() {
    let folder = Base::Folder(Path::new("/music"));
    assert_eq!(
        resolve(r"Artist\Album\a.mp3", &folder),
        Some(file("/music/Artist/Album/a.mp3"))
    );
    assert_eq!(resolve(r"C:\Music\a.mp3", &folder), None);
    assert_eq!(resolve("c:/Music/a.mp3", &folder), None);
    assert_eq!(resolve(r"\\server\share\a.mp3", &folder), None);
}

#[test]
fn entries_of_a_playlist_from_the_network_name_streams_from_where_it_is() {
    let base = Url::parse("http://radio.example/lists/all.m3u").unwrap();
    let base = Base::Url(&base);
    assert_eq!(
        resolve("one.mp3", &base),
        Some(stream("http://radio.example/lists/one.mp3"))
    );
    assert_eq!(
        resolve("/two.mp3", &base),
        Some(stream("http://radio.example/two.mp3"))
    );
    assert_eq!(
        resolve(r"sub\three.mp3", &base),
        Some(stream("http://radio.example/lists/sub/three.mp3"))
    );
    assert_eq!(
        resolve("rtmp://other.example/live", &base),
        Some(stream("rtmp://other.example/live"))
    );
    // Nothing here, which a file of the playlist's would.
    assert_eq!(resolve("file:///Users/", &base), None);
    assert_eq!(resolve("FILE:///etc/hosts", &base), None);
}

#[test]
fn a_playlist_on_the_internet_names_nothing_here_nor_on_the_lan() {
    let base = Url::parse("http://radio.example/lists/all.m3u").unwrap();
    let base = Base::Url(&base);
    for public in [
        "https://cdn.example/live.aac",
        "http://93.184.216.34/live",
        "http://[2606:2800:220:1::1]/live",
        "rtmp://8.8.8.8/live",
        "rtsp://cams.example.org./one",
    ] {
        assert_eq!(resolve(public, &base), Some(stream(public)), "{public}");
    }
    for refused in [
        "http://127.0.0.1/",
        "http://localhost:8080/",
        "http://api.localhost/",
        "http://[::1]/",
        "http://192.168.1.1/apply.cgi?enable=1",
        "http://10.0.0.2/",
        "http://172.16.0.1/",
        "http://169.254.169.254/latest/meta-data",
        "http://100.64.0.1/",
        "http://0.0.0.0/",
        "http://255.255.255.255/",
        "http://[fe80::1]/",
        "http://[fd00::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://2130706433/",
        "http://0x7f.1/",
        "http://nas/music.mp3",
        "http://printer.local/",
        "rtmp://127.0.0.1/live",
        "rtmp://127.1/live",
        "rtsp://[::1]/cam",
        "tcp://127.0.0.1:6379",
        "tcp://radio.example:6379",
        "udp://@:5000",
        "udp://radio.example:5000",
        "rtp://radio.example:5004",
        "//192.168.1.1/a.mp3",
    ] {
        assert_eq!(resolve(refused, &base), None, "{refused}");
    }
}

#[test]
fn a_playlist_on_the_lan_or_here_names_streams_there() {
    for at in [
        "http://192.168.1.10/list.m3u",
        "http://nas/list.m3u",
        "http://[::1]:8096/list.m3u",
    ] {
        let base = Url::parse(at).unwrap();
        let base = Base::Url(&base);
        for named in [
            "http://192.168.1.20/a.mp3",
            "udp://239.0.0.1:1234",
            "https://cdn.example/b.aac",
        ] {
            assert_eq!(
                resolve(named, &base),
                Some(stream(named)),
                "{named} from {at}"
            );
        }
    }
}

#[test]
fn a_playlist_file_lists_its_files_folders_playlists_and_streams() {
    let dir = test_folder("playlist-file");
    let album = dir.join("album");
    fs::create_dir_all(&album).unwrap();
    for name in ["1.mp3", "2.flac", "cover.jpg"] {
        fs::write(album.join(name), b"").unwrap();
    }
    fs::write(dir.join("inner.pls"), "[playlist]\nFile1=album/2.flac\n").unwrap();
    let list = dir.join("list.m3u");
    fs::write(
        &list,
        "#EXTM3U\nalbum/1.mp3\ninner.pls\nalbum\nhttps://radio.example/live\nmissing.mp3\n",
    )
    .unwrap();
    assert_eq!(
        read(&list).unwrap(),
        [
            Source::File(album.join("1.mp3")),
            Source::File(album.join("2.flac")),
            Source::File(album.join("1.mp3")),
            Source::File(album.join("2.flac")),
            stream("https://radio.example/live"),
            Source::File(dir.join("missing.mp3")),
        ]
    );

    let hls = dir.join("live.m3u8");
    fs::write(&hls, "#EXTM3U\n#EXT-X-TARGETDURATION:6\nsegment.ts\n").unwrap();
    assert_eq!(read(&hls), None, "an HLS playlist is a stream");
    assert_eq!(read(&dir.join("gone.m3u")), None);
}

#[test]
fn playlists_listing_themselves_are_followed_only_so_far() {
    let dir = test_folder("playlist-loop");
    fs::create_dir_all(&dir).unwrap();
    let list = dir.join("loop.m3u");
    fs::write(&list, "a.mp3\nloop.m3u\n").unwrap();
    let listed = read(&list).unwrap();
    assert_eq!(listed.len(), MAX_DEPTH + 2);
    assert_eq!(listed.last(), Some(&Source::File(list)));
}

#[test]
fn a_playlist_over_http_lists_its_streams_from_where_it_came_from() {
    ffmpeg_next::init().unwrap();
    let dir = test_folder("playlist-served");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("radio.pls"),
        "[playlist]\nFile1=low.mp3\nFile2=http://other.example/high\n",
    )
    .unwrap();
    let addr = http::serve(dir, None);
    assert_eq!(
        fetch(&format!("http://{addr}/radio.pls")).unwrap(),
        [
            stream(&format!("http://{addr}/low.mp3")),
            stream("http://other.example/high"),
        ]
    );
    assert_eq!(fetch(&format!("http://{addr}/missing.pls")), None);
}

/// Files of `names` made in `folder`, as the sources they are.
fn made(folder: &Path, names: &[&str]) -> Vec<Source> {
    names
        .iter()
        .map(|name| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"").unwrap();
            Source::File(path)
        })
        .collect()
}

/// `text` saved as a playlist in `folder`, and read back.
fn saved_and_read(folder: &Path, text: &str) -> Vec<Source> {
    let list = folder.join("saved.m3u8");
    fs::write(&list, text).unwrap();
    read(&list).unwrap()
}

#[test]
fn written_names_files_from_its_folder_and_streams_by_their_urls() {
    let dir = test_folder("playlist-written");
    let lists = dir.join("lists");
    let mut sources = made(&lists, &["here.mp3", "in/1.mp3"]);
    sources.extend(made(&dir, &["album/2 two.flac"]));
    sources.push(stream("https://radio.example/live?id=1"));
    let text = written(&sources, &lists);
    assert_eq!(
        text,
        "#EXTM3U\nhere.mp3\nin/1.mp3\n../album/2 two.flac\nhttps://radio.example/live?id=1\n"
    );
    assert_eq!(
        saved_and_read(&lists, &text),
        sources,
        "read back as they were"
    );
}

#[test]
fn written_names_files_on_another_disk_or_gone_in_full() {
    let dir = test_folder("playlist-written-far");
    // The devices' folder is a file system of its own.
    let far = Source::File(PathBuf::from("/dev/null"));
    let gone = dir.join("gone.mp3");
    let text = written(&[far, Source::File(gone.clone())], &dir);
    assert_eq!(text, format!("#EXTM3U\n/dev/null\n{}\n", gone.display()));
}

#[test]
fn written_names_a_file_read_back_as_another_by_its_url() {
    let dir = test_folder("playlist-written-odd");
    let names = [
        "#1.mp3",
        " lead.mp3",
        "trail.mp3 ",
        "back\\slash.mp3",
        "line\nbreak.mp3",
        "C:drive.mp3",
    ];
    let sources = made(&dir, &names);
    let text = written(&sources, &dir);
    for line in text.lines().skip(1) {
        assert!(line.starts_with("file:///"), "{line:?}");
    }
    assert_eq!(saved_and_read(&dir, &text), sources);
}
