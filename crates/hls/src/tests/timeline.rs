use std::time::Duration;

use url::Url;

use super::*;

fn base() -> Url {
    Url::parse("http://example.com/v2/prog_index.m3u8").unwrap()
}

/// A playlist of `count` segments, each `seconds` long, that ends.
fn cut_in(seconds: f64, count: usize) -> MediaPlaylist {
    let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:{}\n", seconds.ceil());
    for number in 0..count {
        text += &format!("#EXTINF:{seconds},\n{number}.ts\n");
    }
    MediaPlaylist::parse(&(text + "#EXT-X-ENDLIST\n"), &base(), None).unwrap()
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
    MediaPlaylist::parse(&text, &base(), None).unwrap()
}

/// A playlist of three segments of one file, each after the one before.
fn ranges() -> MediaPlaylist {
    let text = "#EXTM3U\n#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"719@0\"\n\
        #EXTINF:6,\n#EXT-X-BYTERANGE:274201@719\nmain.mp4\n\
        #EXTINF:6,\n#EXT-X-BYTERANGE:280451@274920\nmain.mp4\n\
        #EXTINF:5.5,\n#EXT-X-BYTERANGE:282332\nmain.mp4\n\
        #EXTINF:10,\nc.ts\n#EXT-X-ENDLIST\n";
    MediaPlaylist::parse(text, &base(), None).unwrap()
}

#[test]
fn it_finds_a_segment_by_its_address_and_offset() {
    let list = ranges();
    let url = "http://example.com/v2/main.mp4";
    assert_eq!(list.find(url, Some(274_920)), Some(1));
    assert_eq!(list.find(url, Some(0)), None, "the map is no segment");
    assert_eq!(list.find(url, None), None);
    assert_eq!(list.find("http://example.com/v4/main.mp4", Some(719)), None);
    assert_eq!(list.find("http://example.com/v2/c.ts", None), Some(3));
    assert_eq!(list.find("http://example.com/v2/c.ts", Some(0)), None);
}

#[test]
fn it_finds_the_segment_playing_at_a_time() {
    let list = ranges();
    for (seconds, segment) in [
        (-1.0, 0),
        (0.0, 0),
        (5.9, 0),
        (6.0, 1),
        (12.0, 2),
        (17.5, 3),
        (100.0, 3),
    ] {
        assert_eq!(list.index_at(seconds), segment, "at {seconds}");
    }
}

#[test]
fn a_segment_of_another_version_cut_alike_is_the_same_one() {
    let (one, other) = (cut_in(6.0, 5), cut_in(6.0, 5));
    let like: Vec<usize> = (0..5).map(|at| other.matching_index(&one, at)).collect();
    assert_eq!(like, [0, 1, 2, 3, 4]);
    assert_eq!(other.matching_index(&one, 7), 4, "past the end, the last");
}

#[test]
fn a_segment_of_a_version_cut_otherwise_is_the_one_playing_as_it_starts() {
    let (six, four) = (cut_in(6.0, 5), cut_in(4.0, 8));
    let like: Vec<usize> = (0..5).map(|at| four.matching_index(&six, at)).collect();
    assert_eq!(like, [0, 1, 3, 4, 6]);
    let like: Vec<usize> = (0..8).map(|at| six.matching_index(&four, at)).collect();
    assert_eq!(like, [0, 0, 1, 2, 2, 3, 4, 4]);
    assert_eq!(six.matching_index(&four, 9), 4, "past its end, the last");
}

#[test]
fn a_segment_is_found_by_its_number_or_the_nearest_listed() {
    let list = live(10, 4, 6.0);
    assert_eq!(list.sequence_of(0), 10);
    assert_eq!(list.sequence_of(3), 13);
    assert_eq!(list.index_of(12), 2);
    assert_eq!(list.index_of(7), 0, "gone from the list: the first");
    assert_eq!(list.index_of(20), 3, "not listed yet: the last");
    assert_eq!(list.index_of(u64::MAX), 3);
    assert!(list.reaches(13) && list.reaches(2), "listed, or gone");
    assert!(!list.reaches(14), "not listed yet");
}

#[test]
fn a_live_stream_starts_three_segments_from_the_end() {
    assert_eq!(live(10, 6, 6.0).default_start(), 3);
    assert_eq!(live(10, 3, 6.0).default_start(), 0);
    assert_eq!(live(10, 2, 6.0).default_start(), 0, "fewer: the first");
    assert_eq!(
        cut_in(6.0, 6).default_start(),
        0,
        "one that ends: the first"
    );
}

/// Where `list` starts as `EXT-X-START` asks for `offset`, exactly there
/// if `precise`.
fn asked(list: &MediaPlaylist, offset: f64, precise: bool) -> Option<f64> {
    list.requested_start(Some(Start { offset, precise }))
}

#[test]
fn it_starts_at_the_segment_playing_where_it_asks_or_exactly_there() {
    let list = cut_in(6.0, 4);
    for (offset, segment, exact) in [
        (0.0, 0.0, 0.0),
        (6.0, 6.0, 6.0),
        (13.5, 12.0, 13.5),
        (-1.0, 18.0, 23.0),
        (-24.0, 0.0, 0.0),
    ] {
        assert_eq!(asked(&list, offset, false), Some(segment), "at {offset}");
        assert_eq!(asked(&list, offset, true), Some(exact), "exactly {offset}");
    }
}

#[test]
fn asked_to_start_past_either_end_it_starts_at_its_first_segment_or_its_last() {
    let list = cut_in(6.0, 4);
    for precise in [false, true] {
        for offset in [24.0, 1000.0, f64::MAX] {
            assert_eq!(asked(&list, offset, precise), Some(18.0), "{offset}");
        }
        for offset in [-24.5, -1000.0, f64::MIN] {
            assert_eq!(asked(&list, offset, precise), Some(0.0), "{offset}");
        }
    }
}

#[test]
fn it_starts_nowhere_of_its_own_unless_asked_or_with_no_segments() {
    assert_eq!(cut_in(6.0, 4).requested_start(None), None);
    assert_eq!(asked(&cut_in(6.0, 0), 3.0, true), None);
}

#[test]
fn a_live_stream_starts_at_a_segment_no_nearer_its_end_than_the_third_from_it() {
    let mut list = live(10, 5, 6.0);
    for (offset, segment) in [
        (0.0, 0.0),
        (7.0, 6.0),
        (-20.0, 6.0),
        (-1000.0, 0.0),
        (-1.0, 12.0),
        (29.0, 12.0),
        (1000.0, 12.0),
    ] {
        assert_eq!(asked(&list, offset, false), Some(segment), "at {offset}");
        assert_eq!(asked(&list, offset, true), Some(segment), "never exactly");
    }
    // Read again two segments on, its offsets are from its first then.
    let mut on = live(12, 5, 6.0);
    on.align_to(&list);
    assert_eq!(asked(&on, 7.0, false), Some(18.0));
    assert_eq!(asked(&on, -20.0, false), Some(18.0));
    list.segments.truncate(2);
    assert_eq!(asked(&list, -1.0, false), Some(0.0), "all there is");
}

#[test]
fn a_live_list_read_again_keeps_the_timeline_of_the_one_before() {
    let before = live(10, 4, 6.0);
    let mut again = live(12, 4, 6.0);
    again.align_to(&before);
    let starts: Vec<f64> = again.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [12.0, 18.0, 24.0, 30.0], "12 starts where it did");
    let mut later = live(20, 2, 4.0);
    later.align_to(&again);
    assert_eq!(
        later.segments[0].start, 60.0,
        "with none alike, 20 starts five segments after 15 did"
    );
    let mut earlier = live(2, 2, 6.0);
    earlier.align_to(&before);
    assert_eq!(earlier.segments[0].start, -48.0, "before, as far before");
    let mut none = live(30, 0, 6.0);
    none.align_to(&before);
    assert!(none.segments.is_empty());
}

#[test]
fn a_live_list_read_again_is_placed_by_a_segment_both_list_whatever_their_lengths() {
    let before = lasting(10, &[6.0, 6.0, 6.0, 2.0]);
    let mut again = lasting(12, &[6.0, 2.0, 4.0]);
    again.align_to(&before);
    let starts: Vec<f64> = again.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [12.0, 18.0, 20.0], "12 starts where it did before");
}

#[test]
fn a_segment_of_another_live_version_is_the_one_numbered_alike() {
    let (one, other) = (live(10, 4, 6.0), live(12, 4, 6.0));
    assert_eq!(other.matching_index(&one, 3), 1, "13 is its second");
    assert_eq!(other.matching_index(&one, 0), 0, "10 is gone: its first");
    assert_eq!(
        one.matching_index(&other, 3),
        3,
        "15 is not listed yet: its last"
    );
    let ended = cut_in(6.0, 20);
    assert_eq!(
        ended.matching_index(&one, 1),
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
    other.align_to(&one);
    assert_eq!(other.matching_index(&one, 2), 0, "12 starts it, at 12 s");
    assert_eq!(other.matching_index(&one, 3), 1);
    assert_eq!(other.matching_index(&one, 0), 0, "before it: its first");
    assert_eq!(one.matching_index(&other, 3), 3, "after it: its last");
}

#[test]
fn a_live_playlist_is_read_again_once_as_old_as_its_last_segment_is_long() {
    assert_eq!(
        lasting(0, &[6.0, 4.0]).reload_after(),
        Duration::from_secs(4)
    );
    assert_eq!(
        lasting(0, &[0.1]).reload_after(),
        Duration::from_millis(500),
        "at least half a second"
    );
    assert_eq!(
        lasting(0, &[0.0]).reload_after(),
        Duration::from_millis(500)
    );
    assert_eq!(
        lasting(0, &[600.0]).reload_after(),
        Duration::from_secs(60),
        "at most a minute"
    );
    assert_eq!(lasting(0, &[1e300]).reload_after(), Duration::from_secs(60));
    assert_eq!(
        lasting(0, &[]).reload_after(),
        Duration::from_millis(500),
        "with none, soon"
    );
}
