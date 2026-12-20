use url::Url;

use super::*;

/// Of FFmpeg 9.1's tests of `ff_make_absolute_url` (`libavformat/tests/url.c`),
/// each one on an HTTP address: its base, the address relative to it, and
/// the address made whole, as FFmpeg makes it. Its tests from RFC 3986's
/// examples (5.4) are among them.
const AS_FFMPEG_JOINS: [(&str, &str, &str); 61] = [
    ("http://server/foo/", "baz", "http://server/foo/baz"),
    ("http://server/foo/bar", "baz", "http://server/foo/baz"),
    ("http://server/foo/", "../baz", "http://server/baz"),
    (
        "http://server/foo/bar/123",
        "../../baz",
        "http://server/baz",
    ),
    ("http://server/foo/bar/123", "/baz", "http://server/baz"),
    (
        "http://server/foo/bar/123",
        "https://other/url",
        "https://other/url",
    ),
    (
        "http://server/foo/bar?param=value/with/slashes",
        "/baz",
        "http://server/baz",
    ),
    (
        "http://server/foo/bar?param&otherparam",
        "?someparam",
        "http://server/foo/bar?someparam",
    ),
    ("http://server/foo/bar", "//other/url", "http://other/url"),
    (
        "http://server/foo/bar",
        "../../../../../other/url",
        "http://server/other/url",
    ),
    (
        "http://server/foo/bar",
        "/../../../../../other/url",
        "http://server/other/url",
    ),
    (
        "http://server/foo/bar",
        "/test/../../../../../other/url",
        "http://server/other/url",
    ),
    (
        "http://server/foo/bar",
        "/test/../../test/../../../other/url",
        "http://server/other/url",
    ),
    ("http://server/foo//bar/", "../../", "http://server/foo/"),
    ("http://server/foo/bar", "./", "http://server/foo/"),
    (
        "http://server/foo/bar",
        ".dotfile",
        "http://server/foo/.dotfile",
    ),
    (
        "http://server/foo/bar",
        "..doubledotfile",
        "http://server/foo/..doubledotfile",
    ),
    (
        "http://server/foo/bar",
        "double..dotfile",
        "http://server/foo/double..dotfile",
    ),
    (
        "http://server/foo/bar",
        "doubledotfile..",
        "http://server/foo/doubledotfile..",
    ),
    ("http://a/b", "//srv/shr/file", "http://srv/shr/file"),
    ("http://a/b/c/d;p?q", "g:h", "g:h"),
    ("http://a/b/c/d;p?q", "g", "http://a/b/c/g"),
    ("http://a/b/c/d;p?q", "./g", "http://a/b/c/g"),
    ("http://a/b/c/d;p?q", "g/", "http://a/b/c/g/"),
    ("http://a/b/c/d;p?q", "/g", "http://a/g"),
    ("http://a/b/c/d;p?q", "?y", "http://a/b/c/d;p?y"),
    ("http://a/b/c/d;p?q", "g?y", "http://a/b/c/g?y"),
    ("http://a/b/c/d;p?q", "#s", "http://a/b/c/d;p?q#s"),
    ("http://a/b/c/d;p?q", "g#s", "http://a/b/c/g#s"),
    ("http://a/b/c/d;p?q", "g?y#s", "http://a/b/c/g?y#s"),
    ("http://a/b/c/d;p?q", ";x", "http://a/b/c/;x"),
    ("http://a/b/c/d;p?q", "g;x", "http://a/b/c/g;x"),
    ("http://a/b/c/d;p?q", "g;x?y#s", "http://a/b/c/g;x?y#s"),
    ("http://a/b/c/d;p?q", "", "http://a/b/c/d;p?q"),
    ("http://a/b/c/d;p?q", ".", "http://a/b/c/"),
    ("http://a/b/c/d;p?q", "./", "http://a/b/c/"),
    ("http://a/b/c/d;p?q", "..", "http://a/b/"),
    ("http://a/b/c/d;p?q", "../", "http://a/b/"),
    ("http://a/b/c/d;p?q", "../g", "http://a/b/g"),
    ("http://a/b/c/d;p?q", "../..", "http://a/"),
    ("http://a/b/c/d;p?q", "../../", "http://a/"),
    ("http://a/b/c/d;p?q", "../../g", "http://a/g"),
    ("http://a/b/c/d;p?q", "../../../g", "http://a/g"),
    ("http://a/b/c/d;p?q", "../../../../g", "http://a/g"),
    ("http://a/b/c/d;p?q", "/./g", "http://a/g"),
    ("http://a/b/c/d;p?q", "/../g", "http://a/g"),
    ("http://a/b/c/d;p?q", "g.", "http://a/b/c/g."),
    ("http://a/b/c/d;p?q", ".g", "http://a/b/c/.g"),
    ("http://a/b/c/d;p?q", "g..", "http://a/b/c/g.."),
    ("http://a/b/c/d;p?q", "..g", "http://a/b/c/..g"),
    ("http://a/b/c/d;p?q", "./../g", "http://a/b/g"),
    ("http://a/b/c/d;p?q", "./g/.", "http://a/b/c/g/"),
    ("http://a/b/c/d;p?q", "g/./h", "http://a/b/c/g/h"),
    ("http://a/b/c/d;p?q", "g/../h", "http://a/b/c/h"),
    ("http://a/b/c/d;p?q", "g;x=1/./y", "http://a/b/c/g;x=1/y"),
    ("http://a/b/c/d;p?q", "g;x=1/../y", "http://a/b/c/y"),
    ("http://a/b/c/d;p?q", "g?y/./x", "http://a/b/c/g?y/./x"),
    ("http://a/b/c/d;p?q", "g?y/../x", "http://a/b/c/g?y/../x"),
    ("http://a/b/c/d;p?q", "g#s/./x", "http://a/b/c/g#s/./x"),
    ("http://a/b/c/d;p?q", "g#s/../x", "http://a/b/c/g#s/../x"),
    ("http://a/b", "d:\\file", "d:\\file"),
];

#[test]
fn an_address_is_made_whole_as_ffmpeg_makes_it() {
    let otherwise: Vec<String> = (AS_FFMPEG_JOINS.iter())
        .filter_map(|(base, relative, whole)| {
            let joined = join(&Url::parse(base).unwrap(), relative).unwrap();
            (joined.as_str() != *whole).then(|| format!("{base} + {relative:?}: {joined}"))
        })
        .collect();
    assert!(otherwise.is_empty(), "{otherwise:#?}");
}

/// FFmpeg's other tests on an HTTP address, where a browser, as this
/// crate, makes them otherwise: a backslash in an HTTP address is a
/// slash, an HTTP address with no path has `/`, a scheme is lowercase, and
/// a `file:` address is whole.
#[test]
fn an_address_is_made_whole_as_a_browser_makes_it_where_ffmpeg_differs() {
    for (base, relative, ffmpeg, whole) in [
        (
            "http://a/b",
            "\\\\srv\\shr\\file",
            "http://a/\\\\srv\\shr\\file",
            "http://srv/shr/file",
        ),
        ("http://a/b/c/d;p?q", "//g", "http://g", "http://g/"),
        ("http://a/b", "C:/file", "C:/file", "c:/file"),
        (
            "http://server/foo/bar",
            "file:../baz/qux",
            "file:../baz/qux",
            "file:///baz/qux",
        ),
    ] {
        let joined = join(&Url::parse(base).unwrap(), relative).unwrap();
        assert_eq!(
            joined.as_str(),
            whole,
            "{base} + {relative:?}, {ffmpeg} to FFmpeg"
        );
    }
}

#[test]
fn an_address_that_is_not_one_says_so() {
    let base = Url::parse("http://example.com/a/list.m3u8").unwrap();
    for relative in ["http://[::1", "http://", "https://exa mple.com/"] {
        assert_eq!(
            join(&base, relative),
            Err(Error::BadUri(relative.into())),
            "{relative:?}"
        );
    }
}

#[test]
fn its_lines_are_trimmed_none_empty_the_first_without_a_byte_order_mark() {
    let found: Vec<&str> = lines("\u{feff}#EXTM3U\r\n\r\n  a.ts \n\t\n#EXT-X-ENDLIST").collect();
    assert_eq!(found, ["#EXTM3U", "a.ts", "#EXT-X-ENDLIST"]);
}
