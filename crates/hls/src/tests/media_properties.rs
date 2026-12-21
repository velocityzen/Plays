use hegel::TestCase;
use hegel::generators as gs;
use url::Url;

use super::*;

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

/// However its segments are written, a playlist lists each as written:
/// numbered on from its first, each starting where the one before ends.
#[hegel::test]
fn a_playlist_lists_each_segment_as_written(tc: TestCase) {
    let segments = tc.draw(gs::vecs(listed()).max_size(12));
    let sequence = tc.draw(gs::integers::<u16>());
    let base = Url::parse("http://example.com/a/list.m3u8").unwrap();
    let list = MediaPlaylist::parse(&written(sequence, &segments), &base, None).unwrap();
    assert_eq!(list.segments.len(), segments.len());
    let mut start = 0.0;
    let mut discontinuities = 0;
    for (at, (segment, (file, range, tenths, discontinuity, key))) in
        list.segments.iter().zip(&segments).enumerate()
    {
        assert_eq!(
            segment.url.as_str(),
            format!("http://example.com/a/{file}.ts")
        );
        assert_eq!(segment.sequence, u64::from(sequence) + at as u64);
        let range = range.map(|(offset, length)| (u64::from(offset), u64::from(length)));
        assert_eq!(segment.range, range);
        assert!((segment.duration - f64::from(*tenths) / 10.0).abs() < 1e-9);
        assert!((segment.start - start).abs() < 1e-6);
        discontinuities += u64::from(*discontinuity);
        assert_eq!(segment.discontinuities, discontinuities);
        let named = key.map(|key| format!("http://example.com/a/keys/{key}"));
        assert_eq!(
            segment.key.as_ref().and_then(|k| k.attributes.get("URI")),
            named.as_deref()
        );
        assert_eq!(
            segment.map.as_ref().map(|m| m.url.as_str()),
            Some("http://example.com/a/init.mp4")
        );
        start += segment.duration;
    }
}

/// Whatever text it is given, it reads a playlist or says why not, and
/// what it reads starts each segment where the one before ends.
#[hegel::test]
fn any_text_reads_as_a_playlist_or_says_why_not(tc: TestCase) {
    let lines = gs::sampled_from(vec![
        "#EXTINF:4,",
        "#EXTINF:x,",
        "#EXT-X-BYTERANGE:10@5",
        "#EXT-X-BYTERANGE:10",
        "#EXT-X-BYTERANGE:18446744073709551615@18446744073709551615",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"",
        "#EXT-X-KEY:METHOD=NONE",
        "#EXT-X-MAP:URI=\"i.mp4\"",
        "#EXT-X-DISCONTINUITY",
        "#EXT-X-ENDLIST",
        "#EXT-X-MEDIA-SEQUENCE:18446744073709551615",
        "#EXT-X-DEFINE:NAME=\"a\",VALUE=\"b\"",
        "#EXT-X-START:TIME-OFFSET=-3",
        "{$a}.ts",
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
    let mut start = 0.0;
    for segment in &list.segments {
        assert!((segment.start - start).abs() < 1e-9, "{text}");
        start += segment.duration;
    }
}
