use url::Url;

use super::*;

fn base() -> Url {
    Url::parse("http://example.com/v2/prog_index.m3u8").unwrap()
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

/// A segment as listed: its address, bytes, length and start.
type Listed<'a> = (&'a str, Option<(u64, u64)>, f64, f64);

#[test]
fn it_lists_each_segment_with_its_bytes_and_times() {
    let list = MediaPlaylist::parse(BYTE_RANGES, &base()).unwrap();
    let url = "http://example.com/v2/main.mp4";
    let listed: Vec<Listed> = list
        .segments
        .iter()
        .map(|s| (s.url.as_str(), s.range, s.duration, s.start))
        .collect();
    assert_eq!(
        listed,
        [
            (url, Some((719, 274_201)), 6.0, 0.0),
            (url, Some((274_920, 280_451)), 6.0, 6.0),
            // No offset: where the one before ends.
            (url, Some((555_371, 282_332)), 5.5, 12.0),
        ]
    );
    assert!(list.ended);
    assert!(list.segments.iter().all(Segment::is_clear));
}

#[test]
fn cut_it_starts_at_a_segment_with_its_number_and_map() {
    let list = MediaPlaylist::parse(BYTE_RANGES, &base()).unwrap();
    assert_eq!(
        list.cut(1),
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
    let list = MediaPlaylist::parse(BYTE_RANGES, &base()).unwrap();
    let again = MediaPlaylist::parse(&list.cut(0), &base()).unwrap();
    assert_eq!(again, list);
}

#[test]
fn a_segment_with_no_offset_after_another_file_is_not_read() {
    let text = "#EXTM3U
#EXTINF:6,
#EXT-X-BYTERANGE:100@0
a.mp4
#EXTINF:6,
#EXT-X-BYTERANGE:100
b.mp4
";
    assert_eq!(MediaPlaylist::parse(text, &base()), None);
    let first = "#EXTM3U\n#EXTINF:6,\n#EXT-X-BYTERANGE:100\na.mp4\n";
    assert_eq!(
        MediaPlaylist::parse(first, &base()),
        None,
        "nothing before it"
    );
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
    let list = MediaPlaylist::parse(KEYS, &base()).unwrap();
    let clear: Vec<bool> = list.segments.iter().map(Segment::is_clear).collect();
    assert_eq!(clear, [false, false, true, false]);
    assert_eq!(
        list.cut(1),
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
        !list.cut(2).contains("METHOD=NONE"),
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
    let list = MediaPlaylist::parse(text, &base()).unwrap();
    assert!(!list.ended, "it is live");
    assert_eq!(
        list.cut(1),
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
        list.cut(2),
        "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:2\n#EXT-X-DISCONTINUITY-SEQUENCE:4\n\
         #EXTINF:10,\nhttp://example.com/v2/c.ts\n#EXT-X-ENDLIST\n",
        "a live list ends where it is now"
    );
}

#[test]
fn it_finds_a_segment_by_its_address_and_offset() {
    let list = MediaPlaylist::parse(BYTE_RANGES, &base()).unwrap();
    let url = "http://example.com/v2/main.mp4";
    assert_eq!(list.find(url, Some(274_920)), Some(1));
    assert_eq!(list.find(url, Some(0)), None, "the map is no segment");
    assert_eq!(list.find(url, None), None);
    assert_eq!(list.find("http://example.com/v4/main.mp4", Some(719)), None);
    let keys = MediaPlaylist::parse(KEYS, &base()).unwrap();
    assert_eq!(keys.find("http://example.com/v2/c.ts", None), Some(2));
    assert_eq!(keys.find("http://example.com/v2/c.ts", Some(0)), None);
}

#[test]
fn it_finds_the_segment_playing_at_a_time() {
    let list = MediaPlaylist::parse(BYTE_RANGES, &base()).unwrap();
    for (seconds, segment) in [
        (-1.0, 0),
        (0.0, 0),
        (5.9, 0),
        (6.0, 1),
        (12.0, 2),
        (100.0, 2),
    ] {
        assert_eq!(list.at(seconds), segment, "at {seconds}");
    }
}

#[test]
fn what_is_not_a_media_playlist_is_not_read() {
    for text in [
        "",
        "#EXTINF:10,\na.ts\n",
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n",
        "#EXTM3U\n#EXT-X-DEFINE:NAME=\"a\",VALUE=\"b\"\n#EXTINF:10,\n{$a}.ts\n",
        "#EXTM3U\n#EXTINF:ten,\na.ts\n",
        "#EXTM3U\n#EXTINF:NaN,\na.ts\n",
        "#EXTM3U\na.ts\n",
        "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:x\n",
        "#EXTM3U\n#EXTINF:10,\n#EXT-X-BYTERANGE:a@0\na.ts\n",
    ] {
        assert_eq!(MediaPlaylist::parse(text, &base()), None, "{text:?}");
    }
    let empty = MediaPlaylist::parse("\u{feff}#EXTM3U\n#EXT-X-ENDLIST\n", &base()).unwrap();
    assert!(empty.segments.is_empty());
}

/// Bytes of one file, each segment after the one before, but where it
/// says otherwise.
const RUNS: &str = "#EXTM3U
#EXT-X-TARGETDURATION:6
#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"100@0\"
#EXTINF:6,
#EXT-X-BYTERANGE:1000@100
main.mp4
#EXTINF:6,
#EXT-X-BYTERANGE:1000@1100
main.mp4
#EXTINF:6,
#EXT-X-BYTERANGE:1000@2200
main.mp4
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"
#EXTINF:6,
#EXT-X-BYTERANGE:1000@3200
main.mp4
#EXT-X-KEY:METHOD=NONE
#EXTINF:6,
#EXT-X-BYTERANGE:1000@4200
main.mp4
#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"100@9000\"
#EXTINF:6,
#EXT-X-BYTERANGE:1000@5200
main.mp4
#EXTINF:6,
#EXT-X-BYTERANGE:1000@6200
other.mp4
#EXTINF:6,
whole.ts
#EXT-X-ENDLIST
";

#[test]
fn a_segment_is_followed_on_as_ffmpeg_reads_on_from_it() {
    let list = MediaPlaylist::parse(RUNS, &base()).unwrap();
    let followed: Vec<bool> = (list.segments.windows(2))
        .map(|pair| pair[0].is_followed_by(&pair[1]))
        .collect();
    assert_eq!(
        followed,
        [
            true, false, // a gap
            false, // to one encrypted
            false, // from one encrypted
            false, // to another map
            false, // to another file
            false, // to a whole file
        ]
    );
}

/// A playlist of `count` segments, each `seconds` long.
fn cut_in(seconds: f64, count: usize) -> MediaPlaylist {
    let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:{}\n", seconds.ceil());
    for number in 0..count {
        text += &format!("#EXTINF:{seconds},\n{number}.ts\n");
    }
    MediaPlaylist::parse(&(text + "#EXT-X-ENDLIST\n"), &base()).unwrap()
}

#[test]
fn a_segment_of_another_version_cut_alike_is_the_same_one() {
    let (one, other) = (cut_in(6.0, 5), cut_in(6.0, 5));
    let like: Vec<usize> = (0..5).map(|at| other.segment_like(&one, at)).collect();
    assert_eq!(like, [0, 1, 2, 3, 4]);
    assert_eq!(other.segment_like(&one, 7), 4, "past the end, the last");
}

#[test]
fn a_segment_of_a_version_cut_otherwise_is_the_one_playing_as_it_starts() {
    let (six, four) = (cut_in(6.0, 5), cut_in(4.0, 8));
    let like: Vec<usize> = (0..5).map(|at| four.segment_like(&six, at)).collect();
    assert_eq!(like, [0, 1, 3, 4, 6]);
    let like: Vec<usize> = (0..8).map(|at| six.segment_like(&four, at)).collect();
    assert_eq!(like, [0, 0, 1, 2, 2, 3, 4, 4]);
    assert_eq!(six.segment_like(&four, 9), 4, "past its end, the last");
}

/// A live playlist of `count` segments, each `seconds` long, the first
/// numbered `sequence`.
fn live(sequence: u64, count: usize, seconds: f64) -> MediaPlaylist {
    lasting(sequence, &vec![seconds; count])
}

/// A live playlist whose segments, the first numbered `sequence`, last
/// `lengths`.
fn lasting(sequence: u64, lengths: &[f64]) -> MediaPlaylist {
    let mut text = format!("#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:{sequence}\n");
    for (number, seconds) in (sequence..).zip(lengths) {
        text += &format!("#EXTINF:{seconds},\n{number}.ts\n");
    }
    MediaPlaylist::parse(&text, &base()).unwrap()
}

#[test]
fn a_segment_is_found_by_its_number_or_the_nearest_listed() {
    let list = live(10, 4, 6.0);
    assert_eq!(list.sequence_of(0), 10);
    assert_eq!(list.sequence_of(3), 13);
    assert_eq!(list.numbered(12), 2);
    assert_eq!(list.numbered(7), 0, "gone from the list: the first");
    assert_eq!(list.numbered(20), 3, "not listed yet: the last");
    assert_eq!(list.numbered(u64::MAX), 3);
    assert!(list.reaches(13) && list.reaches(2), "listed, or gone");
    assert!(!list.reaches(14), "not listed yet");
}

#[test]
fn a_live_stream_starts_three_segments_from_the_end() {
    assert_eq!(live(10, 6, 6.0).start(), 3);
    assert_eq!(live(10, 3, 6.0).start(), 0);
    assert_eq!(live(10, 2, 6.0).start(), 0, "fewer: the first");
    assert_eq!(cut_in(6.0, 6).start(), 0, "one that ends: the first");
}

#[test]
fn a_live_list_read_again_keeps_the_timeline_of_the_one_before() {
    let before = live(10, 4, 6.0);
    let mut again = live(12, 4, 6.0);
    again.place(&before);
    let starts: Vec<f64> = again.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [12.0, 18.0, 24.0, 30.0], "12 starts where it did");
    let mut later = live(20, 2, 4.0);
    later.place(&again);
    assert_eq!(
        later.segments[0].start, 60.0,
        "with none alike, 20 starts five segments after 15 did"
    );
    let mut earlier = live(2, 2, 6.0);
    earlier.place(&before);
    assert_eq!(earlier.segments[0].start, -48.0, "before, as far before");
}

#[test]
fn a_live_list_read_again_is_placed_by_a_segment_both_list_whatever_their_lengths() {
    let before = lasting(10, &[6.0, 6.0, 6.0, 2.0]);
    let mut again = lasting(12, &[6.0, 2.0, 4.0]);
    again.place(&before);
    let starts: Vec<f64> = again.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [12.0, 18.0, 20.0], "12 starts where it did before");
}

#[test]
fn a_segment_of_another_live_version_is_the_one_numbered_alike() {
    let (one, other) = (live(10, 4, 6.0), live(12, 4, 6.0));
    assert_eq!(other.segment_like(&one, 3), 1, "13 is its second");
    assert_eq!(other.segment_like(&one, 0), 0, "10 is gone: its first");
    assert_eq!(
        one.segment_like(&other, 3),
        3,
        "15 is not listed yet: its last"
    );
    let ended = cut_in(6.0, 20);
    assert_eq!(
        ended.segment_like(&one, 1),
        11,
        "11 of a list numbered from 0"
    );
}

#[test]
fn a_segment_of_another_version_that_ends_numbered_otherwise_is_the_one_playing_then() {
    let ended = |sequence| {
        let mut list = live(sequence, 4, 6.0);
        list.ended = true;
        list
    };
    let one = ended(10);
    let mut other = ended(12);
    other.place(&one);
    assert_eq!(other.segment_like(&one, 2), 0, "12 starts it, at 12 s");
    assert_eq!(other.segment_like(&one, 3), 1);
    assert_eq!(other.segment_like(&one, 0), 0, "before it: its first");
    assert_eq!(one.segment_like(&other, 3), 3, "after it: its last");
}
