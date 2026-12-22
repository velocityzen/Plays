use hegel::TestCase;
use hegel::generators as gs;
use hls::Segment;
use url::Url;

use super::*;
use hls::MediaPlaylist;

/// A segment a playlist might list: its file, its byte range if it has
/// one, its length in tenths of a second, whether a discontinuity comes
/// before it, and its key if it has one.
type Listed = (u8, Option<(u16, u16)>, u16, bool, Option<u8>);

#[hegel::composite]
fn listed(tc: &TestCase) -> Listed {
    (
        tc.draw(gs::integers::<u8>().max_value(3)),
        tc.draw(gs::optional(hegel::tuples!(
            gs::integers::<u16>(),
            gs::integers::<u16>().min_value(1)
        ))),
        tc.draw(gs::integers::<u16>().min_value(1).max_value(200)),
        tc.draw(gs::booleans()),
        tc.draw(gs::optional(gs::integers::<u8>().max_value(2))),
    )
}

/// The playlist of `segments`, starting at sequence number `sequence`.
fn written(sequence: u16, segments: &[Listed]) -> String {
    let mut text = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:20\n#EXT-X-MEDIA-SEQUENCE:{sequence}\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n"
    );
    for (file, range, tenths, discontinuity, key) in segments {
        match key {
            Some(key) => text.push_str(&format!("#EXT-X-KEY:METHOD=AES-128,URI=\"keys/{key}\"\n")),
            None => text.push_str("#EXT-X-KEY:METHOD=NONE\n"),
        }
        if *discontinuity {
            text.push_str("#EXT-X-DISCONTINUITY\n");
        }
        text.push_str(&format!("#EXTINF:{}.{},\n", tenths / 10, tenths % 10));
        if let Some((offset, length)) = range {
            text.push_str(&format!("#EXT-X-BYTERANGE:{length}@{offset}\n"));
        }
        text.push_str(&format!("{file}.ts\n"));
    }
    text + "#EXT-X-ENDLIST\n"
}

/// What FFmpeg is to read of a segment: its address, number, bytes,
/// length, key and map.
type Read<'a> = (
    &'a str,
    u64,
    Option<(u64, u64)>,
    f64,
    Option<String>,
    Option<String>,
);

/// What FFmpeg is to read of `segment`.
fn read(segment: &Segment) -> Read<'_> {
    (
        segment.url.as_str(),
        segment.sequence,
        segment.range,
        segment.duration,
        segment.key.as_deref().map(hls::Key::tag),
        segment.map.as_deref().map(hls::Map::tag),
    )
}

/// Cut anywhere, a playlist lists the segments from there on, as it
/// listed them, each with its sequence number and its discontinuity
/// sequence number.
#[hegel::test]
fn cut_a_playlist_lists_its_segments_from_there_as_they_were(tc: TestCase) {
    let segments = tc.draw(gs::vecs(listed()).min_size(1).max_size(12));
    let sequence = tc.draw(gs::integers::<u16>());
    let base = Url::parse("http://example.com/a/list.m3u8").unwrap();
    let list = MediaPlaylist::parse(&written(sequence, &segments), &base, None).unwrap();
    assert_eq!(list.segments.len(), segments.len());
    let first = tc.draw(gs::integers::<usize>().max_value(segments.len() - 1));
    let cut = MediaPlaylist::parse(&cut(&list, first), &base, None).unwrap();

    let was: Vec<_> = list.segments[first..].iter().map(read).collect();
    let is: Vec<_> = cut.segments.iter().map(read).collect();
    assert_eq!(is, was);
    assert!(cut.ended);
    assert_eq!(cut.sequence, list.sequence + first as u64);
    let counted = |list: &MediaPlaylist, at: usize| {
        list.discontinuity_sequence + list.segments[at].discontinuities
    };
    for at in 0..cut.segments.len() {
        assert_eq!(counted(&cut, at), counted(&list, first + at));
    }
}

/// Whatever text it is given, it reads a playlist or nothing, and a
/// playlist it reads cuts anywhere into one it reads again.
#[hegel::test]
fn any_text_reads_as_a_playlist_that_cuts_or_as_nothing(tc: TestCase) {
    let lines = gs::sampled_from(vec![
        "#EXTINF:4,",
        "#EXTINF:x,",
        "#EXT-X-BYTERANGE:10@5",
        "#EXT-X-BYTERANGE:10",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"",
        "#EXT-X-KEY:METHOD=NONE",
        "#EXT-X-MAP:URI=\"i.mp4\"",
        "#EXT-X-DISCONTINUITY",
        "#EXT-X-ENDLIST",
        "#EXT-X-VERSION:7",
        "a.ts",
        "b.ts",
        "",
    ]);
    let mut text = String::from("#EXTM3U\n");
    for line in tc.draw(gs::vecs(lines).max_size(20)) {
        text.push_str(line);
        text.push('\n');
    }
    let base = Url::parse("http://example.com/list.m3u8").unwrap();
    let Ok(list) = MediaPlaylist::parse(&text, &base, None) else {
        return;
    };
    for first in 0..list.segments.len() {
        let cut = MediaPlaylist::parse(&cut(&list, first), &base, None).unwrap();
        assert_eq!(cut.segments.len(), list.segments.len() - first);
    }
}
