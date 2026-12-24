use std::path::PathBuf;

use super::*;

fn url(text: &str) -> Source {
    Source::Url(text.to_owned())
}

fn file(path: impl Into<PathBuf>) -> Source {
    Source::File(path.into())
}

fn refused(address: &str) -> Result<Vec<Source>, String> {
    Err(format!("{address}: {NOT_AN_ADDRESS}"))
}

#[test]
fn lines_commas_and_spaces_stand_between_addresses() {
    let three = [
        "https://a.example/one.mp4",
        "rtsp://b.example/live",
        "/c.mkv",
    ];
    for between in ["\n", "\r\n", "\n\n", ",", ", ", " ,\t", " ", ",\n", ",,"] {
        assert_eq!(split(&three.join(between)), three, "{between:?} between");
    }
    assert_eq!(
        split(" ,\n https://a.example/one.mp4, \n\t"),
        ["https://a.example/one.mp4"],
        "nothing before or after it"
    );
    assert_eq!(split(" \n,\t\r\n"), [""; 0]);
}

#[test]
fn a_path_keeps_its_spaces_and_commas() {
    let text = "/Movies/My Film, Part 2.mkv, ~/Movies/a b.mkv /c d.mp4,https://a.example/x";
    assert_eq!(
        split(text),
        [
            "/Movies/My Film, Part 2.mkv",
            "~/Movies/a b.mkv",
            "/c d.mp4",
            "https://a.example/x"
        ]
    );
    assert_eq!(
        split("file:///Movies/a b.mkv file:///Movies/c.mkv"),
        ["file:///Movies/a b.mkv", "file:///Movies/c.mkv"]
    );
}

#[test]
fn a_url_keeps_its_commas_but_ends_at_a_space() {
    let bitrates = "https://a.example/i/film_,500,800,.mp4.csmil/master.m3u8";
    assert_eq!(split(bitrates), [bitrates]);
    assert_eq!(
        split(&format!("{bitrates},{bitrates}, b.mp4")),
        [bitrates, bitrates, "b.mp4"]
    );
}

#[test]
fn a_path_in_quotes_is_whole_whatever_is_in_it() {
    assert_eq!(
        split(r#"'/Movies/a, /b.mkv' "/Movies/It's on.mkv",/c.mkv"#),
        ["'/Movies/a, /b.mkv'", r#""/Movies/It's on.mkv""#, "/c.mkv"]
    );
    assert_eq!(
        sources("'/Movies/a, /b.mkv'\n\"https://a.example/x\""),
        Ok(vec![file("/Movies/a, /b.mkv"), url("https://a.example/x")])
    );
    assert_eq!(sources("'/Movies/a b.mkv"), refused("'/Movies/a b.mkv"));
}

#[test]
fn addresses_name_streams_files_and_folders() {
    assert_eq!(
        sources("HTTPS://a.example/One,file:///Movies/My%20Film.mkv,/Movies"),
        Ok(vec![
            url("https://a.example/One"),
            file("/Movies/My Film.mkv"),
            file("/Movies"),
        ])
    );
    let home = dirs::home_dir().unwrap();
    assert_eq!(
        sources("~/Movies/a b.mkv\n~"),
        Ok(vec![file(home.join("Movies/a b.mkv")), file(home)])
    );
}

#[test]
fn says_which_one_is_no_address_or_that_there_is_none() {
    assert_eq!(
        sources("https://a.example/x\nnope https://b.example/y"),
        refused("nope")
    );
    assert_eq!(sources("not a url"), refused("not a url"));
    assert_eq!(sources("Movies/a.mkv"), refused("Movies/a.mkv"));
    assert_eq!(
        sources("/a.mkv, ftp2://a.example/x"),
        Err("ftp2://a.example/x: ftp2:// streams aren't supported".to_owned())
    );
    assert_eq!(
        sources("file://elsewhere/a.mkv"),
        Err("file://elsewhere/a.mkv: That file:// URL names no file on this computer".to_owned())
    );
    assert_eq!(
        sources("file:///Movies/a%00.mkv"),
        Err("file:///Movies/a%00.mkv: That file:// URL names no file on this computer".to_owned())
    );
    assert_eq!(sources("/Movies/a\0.mkv"), refused("/Movies/a\0.mkv"));
    for nothing in ["", " \n\t\r\n", " , "] {
        assert_eq!(sources(nothing), Err(NONE.to_owned()));
    }
}

#[test]
fn a_long_one_that_wont_do_is_cut_short() {
    let long = format!("é{}", "a".repeat(60));
    let shown = format!("é{}…", "a".repeat(SHOWN - 1));
    assert_eq!(sources(&long), refused(&shown));
    let at_most = "a".repeat(SHOWN);
    assert_eq!(sources(&at_most), refused(&at_most));
}

#[test]
fn is_sure_only_of_urls_and_of_paths_that_plays_opens() {
    for text in [
        "https://a.example/x",
        "/Movies/a b.mkv\n/Movies/c.MP4, rtsp://a.example/live",
        "~/lists/all.m3u8",
    ] {
        assert_eq!(surely(text), sources(text).ok(), "{text}");
        assert!(surely(text).is_some(), "{text}");
    }
    for text in ["", "// a note", "/Movies", "/a.txt", "/a.mkv\nhello"] {
        assert_eq!(surely(text), None, "{text}");
    }
}

#[test]
fn counts_streams_and_files() {
    let some = |streams: usize, files: usize| {
        let streams = std::iter::repeat_n(url("https://a.example/x"), streams);
        let sources: Vec<_> = streams
            .chain(std::iter::repeat_n(file("/a.mkv"), files))
            .collect();
        counted(&sources)
    };
    assert_eq!(some(1, 0), "1 stream");
    assert_eq!(some(0, 1), "1 file");
    assert_eq!(some(2, 1), "2 streams and 1 file");
    assert_eq!(some(1, 12), "1 stream and 12 files");
}
