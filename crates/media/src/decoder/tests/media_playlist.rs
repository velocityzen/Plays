use hls::{MediaPlaylist, Segment, Variables};
use url::Url;

use super::*;

fn base() -> Url {
    Url::parse("http://example.com/v2/prog_index.m3u8").unwrap()
}

fn parse(text: &str) -> MediaPlaylist {
    MediaPlaylist::parse(text, &base(), None).unwrap()
}

/// Apple's fragmented MP4 test stream's version 2, cut to three segments.
const BYTE_RANGES: &str = "#EXTM3U
#EXT-X-TARGETDURATION:6
#EXT-X-VERSION:7
#EXT-X-MEDIA-SEQUENCE:1
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"719@0\"
#EXTINF:6.00000,\t
#EXT-X-BYTERANGE:274201@719
main.mp4
#EXTINF:6.00000,\t
#EXT-X-BYTERANGE:280451@274920
main.mp4
#EXTINF:5.50000,\t
#EXT-X-BYTERANGE:282332
main.mp4
#EXT-X-ENDLIST
";

#[test]
fn cut_it_starts_at_a_segment_with_its_number_and_map() {
    assert_eq!(
        cut(&parse(BYTE_RANGES), 1),
        "#EXTM3U
#EXT-X-TARGETDURATION:6
#EXT-X-VERSION:7
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MEDIA-SEQUENCE:2
#EXT-X-MAP:URI=\"http://example.com/v2/main.mp4\",BYTERANGE=\"719@0\"
#EXTINF:6.00000,
#EXT-X-BYTERANGE:280451@274920
http://example.com/v2/main.mp4
#EXTINF:5.50000,
#EXT-X-BYTERANGE:282332@555371
http://example.com/v2/main.mp4
#EXT-X-ENDLIST
"
    );
}

#[test]
fn cut_at_its_first_segment_it_lists_them_all() {
    let list = parse(BYTE_RANGES);
    assert_eq!(parse(&cut(&list, 0)), list);
}

/// A tag can be long, and there can be many segments.
#[test]
fn cut_it_writes_a_key_and_a_map_once_for_the_segments_that_share_them() {
    let text = cut(&parse(KEYS), 0);
    assert_eq!(text.matches("keys/1").count(), 1, "{text}");
    let text = cut(&parse(BYTE_RANGES), 0);
    assert_eq!(text.matches("#EXT-X-MAP").count(), 1, "{text}");
}

/// Segments encrypted, then clear, then encrypted with another key.
const KEYS: &str = "#EXTM3U
#EXT-X-TARGETDURATION:10
#EXT-X-KEY:METHOD=AES-128,URI=\"keys/1\",IV=0x01
#EXTINF:10,
a.ts
#EXTINF:10,
b.ts
#EXT-X-KEY:METHOD=NONE
#EXTINF:10,
c.ts
#EXT-X-KEY:METHOD=AES-128,URI=\"/keys/2\"
#EXTINF:10,
d.ts
#EXT-X-ENDLIST
";

#[test]
fn cut_it_keeps_each_segments_key() {
    let list = parse(KEYS);
    let clear: Vec<bool> = list.segments.iter().map(Segment::is_clear).collect();
    assert_eq!(clear, [false, false, true, false]);
    assert_eq!(
        cut(&list, 1),
        "#EXTM3U
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:1
#EXT-X-KEY:METHOD=AES-128,URI=\"http://example.com/v2/keys/1\",IV=0x01
#EXTINF:10,
http://example.com/v2/b.ts
#EXT-X-KEY:METHOD=NONE
#EXTINF:10,
http://example.com/v2/c.ts
#EXT-X-KEY:METHOD=AES-128,URI=\"http://example.com/keys/2\"
#EXTINF:10,
http://example.com/v2/d.ts
#EXT-X-ENDLIST
"
    );
    assert!(
        !cut(&list, 2).contains("METHOD=NONE"),
        "a clear first segment needs no key of none"
    );
}

#[test]
fn cut_after_a_discontinuity_it_counts_it() {
    let text = "#EXTM3U
#EXT-X-DISCONTINUITY-SEQUENCE:3
#EXT-X-PROGRAM-DATE-TIME:2026-12-19T10:00:00Z
#EXTINF:10,
a.ts
#EXT-X-DISCONTINUITY
#EXT-X-PROGRAM-DATE-TIME:2026-12-19T11:00:00Z
#EXTINF:10,
b.ts
#EXTINF:10,
c.ts
";
    let list = parse(text);
    assert!(!list.ended, "it is live");
    assert_eq!(
        cut(&list, 1),
        "#EXTM3U
#EXT-X-MEDIA-SEQUENCE:1
#EXT-X-DISCONTINUITY-SEQUENCE:4
#EXT-X-PROGRAM-DATE-TIME:2026-12-19T11:00:00Z
#EXTINF:10,
http://example.com/v2/b.ts
#EXTINF:10,
http://example.com/v2/c.ts
#EXT-X-ENDLIST
"
    );
    assert_eq!(
        cut(&list, 2),
        "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:2\n#EXT-X-DISCONTINUITY-SEQUENCE:4\n\
         #EXTINF:10,\nhttp://example.com/v2/c.ts\n#EXT-X-ENDLIST\n",
        "a live list ends where it is now"
    );
}

#[test]
fn cut_it_lists_its_variables_replaced_as_ffmpeg_reads_none() {
    let url = base();
    let master = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"host\",VALUE=\"https://cdn.example.net\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n";
    let variables: Variables = hls::Master::parse(master, &url).unwrap().variables;
    let text = "#EXTM3U\n#EXT-X-DEFINE:IMPORT=\"host\"\n#EXT-X-MAP:URI=\"{$host}/init.mp4\"\n\
        #EXTINF:6,\n{$host}/0.m4s\n#EXT-X-ENDLIST\n";
    let list = MediaPlaylist::parse(text, &url, Some(&variables)).unwrap();
    assert_eq!(
        cut(&list, 0),
        "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-MAP:URI=\"https://cdn.example.net/init.mp4\"\n\
         #EXTINF:6,\nhttps://cdn.example.net/0.m4s\n#EXT-X-ENDLIST\n"
    );
}
