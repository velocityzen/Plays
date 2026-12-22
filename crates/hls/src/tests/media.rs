use url::Url;

use super::*;

fn base() -> Url {
    Url::parse("http://example.com/v2/prog_index.m3u8").unwrap()
}

fn parse(text: &str) -> Result<MediaPlaylist, Error> {
    MediaPlaylist::parse(text, &base(), None)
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

/// A segment as listed: its address, number, bytes, length and start.
type Listed<'a> = (&'a str, u64, Option<(u64, u64)>, f64, f64);

fn listed(list: &MediaPlaylist) -> Vec<Listed<'_>> {
    (list.segments.iter())
        .map(|s| (s.url.as_str(), s.sequence, s.range, s.duration, s.start))
        .collect()
}

#[test]
fn it_lists_each_segment_with_its_number_bytes_and_times() {
    let list = parse(BYTE_RANGES).unwrap();
    let url = "http://example.com/v2/main.mp4";
    assert_eq!(
        listed(&list),
        [
            (url, 1, Some((719, 274_201)), 6.0, 0.0),
            (url, 2, Some((274_920, 280_451)), 6.0, 6.0),
            // No offset: where the one before ends.
            (url, 3, Some((555_371, 282_332)), 5.5, 12.0),
        ]
    );
    assert!(list.ended);
    assert_eq!(list.sequence, 1);
    assert_eq!(list.target_duration, Some(6.0));
    assert_eq!(
        list.tags,
        [
            "#EXT-X-TARGETDURATION:6",
            "#EXT-X-VERSION:7",
            "#EXT-X-PLAYLIST-TYPE:VOD",
            "#EXT-X-INDEPENDENT-SEGMENTS",
        ]
    );
    assert_eq!(list.segments[0].tags, ["#EXTINF:6.00000,"]);
    assert!(list.segments.iter().all(Segment::is_clear));
    assert!((list.duration() - 17.5).abs() < 1e-9);
}

#[test]
fn each_segment_has_the_map_it_follows_on_from_its_address_made_whole() {
    let list = parse(BYTE_RANGES).unwrap();
    let map = list.segments[2].map.as_ref().unwrap();
    assert_eq!(map.url.as_str(), "http://example.com/v2/main.mp4");
    assert_eq!(map.range, Some((0, 719)));
    assert_eq!(
        map.tag(),
        "#EXT-X-MAP:URI=\"http://example.com/v2/main.mp4\",BYTERANGE=\"719@0\""
    );
    let whole =
        parse("#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100\"\n#EXTINF:6,\na.m4s\n");
    let map = whole.unwrap().segments[0].map.clone().unwrap();
    assert_eq!(map.range, Some((0, 100)), "no offset: from the start");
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
#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"/keys/2\",KEYFORMAT=\"identity\"
#EXTINF:10,
d.ts
#EXT-X-ENDLIST
";

#[test]
fn each_segment_has_the_key_it_is_encrypted_with_its_address_made_whole() {
    let list = parse(KEYS).unwrap();
    let keys: Vec<Option<String>> = (list.segments.iter())
        .map(|segment| segment.key.as_deref().map(Key::tag))
        .collect();
    let first = "#EXT-X-KEY:METHOD=AES-128,URI=\"http://example.com/v2/keys/1\",IV=0x01";
    let other =
        "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"http://example.com/keys/2\",KEYFORMAT=\"identity\"";
    assert_eq!(
        keys,
        [
            Some(first.into()),
            Some(first.into()),
            None,
            Some(other.into())
        ]
    );
    let methods: Vec<&str> = list
        .segments
        .iter()
        .filter_map(|s| s.key.as_deref())
        .map(Key::method)
        .collect();
    assert_eq!(methods, ["AES-128", "AES-128", "SAMPLE-AES"]);
}

#[test]
fn each_segment_counts_the_discontinuities_before_it_and_keeps_its_tags() {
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
    let list = parse(text).unwrap();
    assert!(!list.ended, "it is live");
    assert_eq!(list.discontinuity_sequence, 3);
    let counted: Vec<u64> = list.segments.iter().map(|s| s.discontinuities).collect();
    assert_eq!(counted, [0, 1, 1]);
    assert_eq!(
        list.segments[1].tags,
        [
            "#EXT-X-DISCONTINUITY",
            "#EXT-X-PROGRAM-DATE-TIME:2026-12-19T11:00:00Z",
            "#EXTINF:10,"
        ]
    );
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
fn a_segment_is_followed_on_by_the_next_bytes_of_its_file_with_no_key() {
    let list = parse(RUNS).unwrap();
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

#[test]
fn its_variables_are_replaced_those_it_imports_from_its_master() {
    let text = "#EXTM3U
#EXT-X-DEFINE:IMPORT=\"host\"
#EXT-X-DEFINE:NAME=\"q\",VALUE=\"720\"
#EXT-X-DEFINE:QUERYPARAM=\"token\"
#EXT-X-MAP:URI=\"{$host}/{$q}/init.mp4\"
#EXTINF:6,
{$host}/{$q}/0.m4s?token={$token}
";
    let mut master = Variables::default();
    let url = Url::parse("https://example.com/720.m3u8?token=t1").unwrap();
    master
        .define(
            "NAME=\"host\",VALUE=\"https://cdn.example.net\"",
            &url,
            None,
        )
        .unwrap();
    let list = MediaPlaylist::parse(text, &url, Some(&master)).unwrap();
    let segment = &list.segments[0];
    assert_eq!(
        segment.url.as_str(),
        "https://cdn.example.net/720/0.m4s?token=t1"
    );
    let map = segment.map.as_ref().map(|map| map.url.as_str());
    assert_eq!(map, Some("https://cdn.example.net/720/init.mp4"));
    assert_eq!(
        MediaPlaylist::parse(text, &url, None),
        Err(Error::Undefined("host".into())),
        "with nothing to import"
    );
}

/// Were the values copied into each line, 32 KB would come to 67 MB.
#[test]
fn a_short_playlist_of_many_long_variables_is_refused() {
    let define = format!(
        "#EXT-X-DEFINE:NAME=\"v\",VALUE=\"{}\"\n",
        "x".repeat(16 << 10)
    );
    let segment = |references: usize| format!("#EXTINF:1,\n{}\n", "{$v}".repeat(references));
    let of = |segments: usize| parse(&format!("#EXTM3U\n{define}{}", segment(1).repeat(segments)));
    assert_eq!(of(1024).unwrap().segments.len(), 1024);
    assert_eq!(of(1025), Err(Error::TooLong("v".into())));
    let line = parse(&format!("#EXTM3U\n{define}{}", segment(4096)));
    assert_eq!(line, Err(Error::TooLong("v".into())));
}

/// A copy of a long tag for each segment would be more than there's memory
/// for.
#[test]
fn segments_share_the_key_and_the_map_that_a_tag_names() {
    let long = "x".repeat(1 << 20);
    let text = format!(
        "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\",KEYFORMAT=\"{long}\"\n\
         #EXT-X-MAP:URI=\"i.mp4\",X-NOTE=\"{long}\"\n{}\
         #EXT-X-KEY:METHOD=AES-128,URI=\"k2\"\n#EXT-X-MAP:URI=\"i2.mp4\"\n#EXTINF:1,\na.ts\n",
        "#EXTINF:1,\na.ts\n".repeat(3)
    );
    let segments = parse(&text).unwrap().segments;
    let [first, .., last, other] = &segments[..] else {
        panic!("{} segments", segments.len());
    };
    let same = |a: &Segment, b: &Segment| {
        let (keys, maps) = (
            a.key.as_ref().zip(b.key.as_ref()),
            a.map.as_ref().zip(b.map.as_ref()),
        );
        (
            keys.is_some_and(|(a, b)| Arc::ptr_eq(a, b)),
            maps.is_some_and(|(a, b)| Arc::ptr_eq(a, b)),
        )
    };
    assert_eq!(same(first, last), (true, true));
    assert_eq!(same(last, other), (false, false));
}

#[test]
fn a_playlist_that_is_not_a_media_one_says_why() {
    let cases = [
        ("", Error::NotAPlaylist),
        ("#EXTINF:10,\na.ts\n", Error::NotAPlaylist),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n",
            Error::NotMedia,
        ),
        (
            "#EXTM3U\n#EXTINF:ten,\na.ts\n",
            Error::BadSegment("#EXTINF:ten,".into()),
        ),
        (
            "#EXTM3U\n#EXTINF:NaN,\na.ts\n",
            Error::BadSegment("#EXTINF:NaN,".into()),
        ),
        (
            "#EXTM3U\n#EXTINF:-1,\na.ts\n",
            Error::BadSegment("#EXTINF:-1,".into()),
        ),
        (
            "#EXTM3U\n#EXTINF:2.0,\n",
            Error::BadSegment("#EXTINF:2.0,".into()),
        ),
        ("#EXTM3U\na.ts\n", Error::BadSegment("a.ts".into())),
        (
            "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:x\n",
            Error::BadTag("#EXT-X-MEDIA-SEQUENCE:x".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-DISCONTINUITY-SEQUENCE:-1\n",
            Error::BadTag("#EXT-X-DISCONTINUITY-SEQUENCE:-1".into()),
        ),
        (
            "#EXTM3U\n#EXTINF:10,\n#EXT-X-BYTERANGE:a@0\na.ts\n",
            Error::BadTag("#EXT-X-BYTERANGE:a@0".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-KEY:URI=\"k\"\n",
            Error::BadTag("#EXT-X-KEY:URI=\"k\"".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"http://[::1\"\n",
            Error::BadTag("#EXT-X-KEY:METHOD=AES-128,URI=\"http://[::1\"".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-MAP:BYTERANGE=\"1@0\"\n",
            Error::BadTag("#EXT-X-MAP:BYTERANGE=\"1@0\"".into()),
        ),
        (
            "#EXTM3U\n#EXTINF:10,\nhttp://[::1\n",
            Error::BadUri("http://[::1".into()),
        ),
        (
            "#EXTM3U\n#EXTINF:10,\n{$a}.ts\n",
            Error::Undefined("a".into()),
        ),
    ];
    for (text, error) in cases {
        assert_eq!(parse(text), Err(error), "{text:?}");
    }
    let empty = parse("\u{feff}#EXTM3U\n#EXT-X-ENDLIST\n").unwrap();
    assert!(empty.segments.is_empty() && empty.ended);
}

#[test]
fn a_segment_with_no_offset_after_another_file_is_not_read() {
    let text = "#EXTM3U\n#EXTINF:6,\n#EXT-X-BYTERANGE:100@0\na.mp4\n\
        #EXTINF:6,\n#EXT-X-BYTERANGE:100\nb.mp4\n";
    assert_eq!(parse(text), Err(Error::BadSegment("b.mp4".into())));
    let first = "#EXTM3U\n#EXTINF:6,\n#EXT-X-BYTERANGE:100\na.mp4\n";
    assert_eq!(
        parse(first),
        Err(Error::BadSegment("a.mp4".into())),
        "nothing before it"
    );
}

/// FFmpeg 9.1's `hls-parse-media-start` test: `EXT-X-START` in a live
/// media playlist.
#[test]
fn a_media_playlist_says_where_to_start_as_ffmpeg_reads_it() {
    let list = parse(HLS_PARSE_MEDIA_START).unwrap();
    assert!(!list.ended, "live");
    let start = Start {
        offset: 4.0,
        precise: false,
    };
    assert_eq!(list.start, Some(start));
    assert_eq!(list.start_offset(None), Some(start));
}

/// FFmpeg 9.1's `hls-parse-media-start-endlist` test: `EXT-X-ENDLIST`
/// before the segments ends it all the same.
#[test]
fn a_media_playlist_ended_before_its_segments_ends_as_ffmpeg_reads_it() {
    let text = "#EXTM3U\n#EXT-X-START:TIME-OFFSET=4\n#EXT-X-ENDLIST\n#EXT-X-TARGETDURATION:2\n\
        #EXTINF:2,\nseg0.ts\n#EXTINF:2,\nseg1.ts\n#EXTINF:2,\nseg2.ts\n";
    let list = parse(text).unwrap();
    assert!(list.ended, "finished");
    assert_eq!(list.start.map(|start| start.offset), Some(4.0));
    assert_eq!(list.segments.len(), 3);
}

/// FFmpeg 9.1's `hls-parse-*` tests' playlists (`tests/fate/libavformat.mak`).
const HLS_PARSE_MASTER: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000\na.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=32000\nb.m3u8\n";
const HLS_PARSE_MASTER_START: &str = "#EXTM3U\n#EXT-X-START:TIME-OFFSET=1.5\n\
    #EXT-X-STREAM-INF:BANDWIDTH=64000\na.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=32000\nb.m3u8\n";
const HLS_PARSE_MEDIA: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nseg0.ts\n#EXTINF:2,\nseg1.ts\n#EXTINF:2,\nseg2.ts\n";
const HLS_PARSE_MEDIA_START: &str = "#EXTM3U\n#EXT-X-START:TIME-OFFSET=4\n#EXT-X-TARGETDURATION:2\n\
    #EXTINF:2,\nseg0.ts\n#EXTINF:2,\nseg1.ts\n#EXTINF:2,\nseg2.ts\n";

/// Where each of the variants of `master` starts, with `first` the first
/// variant's playlist and `HLS_PARSE_MEDIA` the second's.
fn starts(master: &str, first: &str) -> Vec<Option<f64>> {
    let master = Master::parse(master, &base()).unwrap();
    assert_eq!(master.variants.len(), 2);
    [first, HLS_PARSE_MEDIA]
        .map(|text| parse(text).unwrap().start_offset(Some(&master)))
        .map(|start| start.map(|start| start.offset))
        .into()
}

/// FFmpeg 9.1's `hls-parse-master-start` and `hls-parse-master-start-media`
/// tests: where a master playlist says to start, each of its media
/// playlists starts.
#[test]
fn where_a_master_playlist_says_to_start_each_variant_starts_as_ffmpeg_reads_it() {
    let master = Master::parse(HLS_PARSE_MASTER_START, &base()).unwrap();
    assert_eq!(master.start.map(|start| start.offset), Some(1.5));
    assert_eq!(
        starts(HLS_PARSE_MASTER_START, HLS_PARSE_MEDIA),
        [Some(1.5), Some(1.5)]
    );
}

/// FFmpeg 9.1's `hls-parse-master-start-override` test: where a master
/// playlist says to start overrides where its media playlist says.
#[test]
fn where_a_master_playlist_says_to_start_overrides_its_variants_as_ffmpeg_reads_it() {
    assert_eq!(
        starts(HLS_PARSE_MASTER_START, HLS_PARSE_MEDIA_START),
        [Some(1.5), Some(1.5)]
    );
}

/// FFmpeg 9.1's `hls-parse-master-media-start` test: where a master
/// playlist says nothing, a media playlist starts where it says itself.
#[test]
fn a_variant_starts_where_it_says_where_its_master_says_nothing_as_ffmpeg_reads_it() {
    assert_eq!(
        starts(HLS_PARSE_MASTER, HLS_PARSE_MEDIA_START),
        [Some(4.0), None]
    );
}

#[test]
fn a_start_says_where_it_is_from_and_whether_exactly() {
    let start = |list: &str| {
        parse(&format!("#EXTM3U\n#EXT-X-START:{list}\n"))
            .unwrap()
            .start
    };
    let at = |offset, precise| Some(Start { offset, precise });
    assert_eq!(start("TIME-OFFSET=-12.5"), at(-12.5, false), "from the end");
    assert_eq!(start("TIME-OFFSET=3,PRECISE=YES"), at(3.0, true));
    assert_eq!(start("PRECISE=NO,TIME-OFFSET=3"), at(3.0, false));
    for ignored in ["PRECISE=YES", "TIME-OFFSET=soon", "TIME-OFFSET=inf", ""] {
        assert_eq!(
            start(ignored),
            None,
            "{ignored:?} is ignored, as FFmpeg ignores it"
        );
    }
}

/// FFmpeg 9.1's `hls-self-variant-demux` test's playlist: a master
/// playlist naming itself as its variant, with a segment of its own. It
/// reads as a master playlist; as its variant's playlist, it is no media
/// playlist, so it never names itself again.
#[test]
fn a_master_playlist_naming_itself_is_no_media_playlist() {
    let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000\nhls-self-variant.m3u8\n\
        #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"en\",URI=\"hls-self-variant-missing.m3u8\"\n\
        #EXTINF:2,\nhls-self-variant.vtt\n";
    let url = Url::parse("http://example.com/hls-self-variant.m3u8").unwrap();
    let master = Master::parse(text, &url).unwrap();
    assert_eq!(master.variants.len(), 1);
    assert_eq!(master.variants[0].url, url);
    assert_eq!(master.renditions.len(), 1);
    assert_eq!(MediaPlaylist::parse(text, &url, None), Err(Error::NotMedia));
}

/// FFmpeg 9.1's `hls-webvtt-demux` and `ts-timed-id3-hls-demux` tests'
/// media playlists (`tests/fate/demux.mak`): subtitles' segments, and one
/// segment that ends.
#[test]
fn ffmpegs_demuxer_tests_media_playlists_list_their_segments() {
    let subtitles = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nhls-webvtt-s0.vtt\n\
        #EXTINF:2,\nhls-webvtt-s1.vtt\n#EXTINF:2,\nhls-webvtt-s2.vtt\n#EXT-X-ENDLIST\n";
    let list = parse(subtitles).unwrap();
    let paths: Vec<&str> = list.segments.iter().map(|s| s.url.path()).collect();
    assert_eq!(
        paths,
        [
            "/v2/hls-webvtt-s0.vtt",
            "/v2/hls-webvtt-s1.vtt",
            "/v2/hls-webvtt-s2.vtt"
        ]
    );
    let starts: Vec<f64> = list.segments.iter().map(|s| s.start).collect();
    assert_eq!(starts, [0.0, 2.0, 4.0]);
    let id3 =
        parse("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nid3.ts\n#EXT-X-ENDLIST\n").unwrap();
    assert_eq!(
        listed(&id3),
        [("http://example.com/v2/id3.ts", 0, None, 2.0, 0.0)]
    );
    assert!(id3.ended);
}

/// Playlists as FFmpeg 9.1's HLS writer writes them, with the lines its
/// tests record (`tests/fate/hlsenc.mak`): `hls-discont-start`,
/// `hls-start-number` and `hls-round-durations`.
#[test]
fn a_playlist_as_ffmpeg_writes_one_lists_its_numbered_segments() {
    let discontinuous = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
        #EXT-X-DISCONTINUITY\n#EXTINF:1.000000,\nhls_discont_start_0.ts\n\
        #EXTINF:1.000000,\nhls_discont_start_1.ts\n#EXTINF:1.000000,\nhls_discont_start_2.ts\n\
        #EXT-X-ENDLIST\n";
    let list = parse(discontinuous).unwrap();
    let counted: Vec<u64> = list.segments.iter().map(|s| s.discontinuities).collect();
    assert_eq!(counted, [1, 1, 1], "one before the first");
    let numbered = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:100\n\
        #EXTINF:1,\nhls_start_number_100.ts\n#EXTINF:1,\nhls_start_number_101.ts\n\
        #EXTINF:1,\nhls_start_number_102.ts\n#EXT-X-ENDLIST\n";
    let list = parse(numbered).unwrap();
    let numbers: Vec<(u64, &str, f64)> = list
        .segments
        .iter()
        .map(|s| (s.sequence, s.url.path(), s.duration))
        .collect();
    assert_eq!(
        numbers,
        [
            (100, "/v2/hls_start_number_100.ts", 1.0),
            (101, "/v2/hls_start_number_101.ts", 1.0),
            (102, "/v2/hls_start_number_102.ts", 1.0),
        ]
    );
}

/// FFmpeg 9.1's `hls-iframes-single-mpegts` and `hls-iframes-single-fmp4`
/// tests: pictures alone, each one's bytes in a single file, as its HLS
/// writer lists them.
#[test]
fn pictures_alone_in_one_file_list_their_bytes_as_ffmpeg_writes_them() {
    let mpegts = "#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-I-FRAMES-ONLY\n#EXT-X-TARGETDURATION:1\n\
        #EXTINF:1.000000,\n#EXT-X-BYTERANGE:4700@0\nhls_iframes_single_mpegts.ts\n\
        #EXTINF:1.000000,\n#EXT-X-BYTERANGE:6204@4700\nhls_iframes_single_mpegts.ts\n\
        #EXTINF:1.000000,\n#EXT-X-BYTERANGE:6392@10904\nhls_iframes_single_mpegts.ts\n#EXT-X-ENDLIST\n";
    let list = parse(mpegts).unwrap();
    let ranges: Vec<Option<(u64, u64)>> = list.segments.iter().map(|s| s.range).collect();
    assert_eq!(
        ranges,
        [Some((0, 4700)), Some((4700, 6204)), Some((10904, 6392))]
    );
    assert!(list.tags.iter().any(|tag| tag == "#EXT-X-I-FRAMES-ONLY"));
    let fmp4 = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-I-FRAMES-ONLY\n#EXT-X-TARGETDURATION:1\n\
        #EXT-X-MAP:URI=\"hls_iframes_single_fmp4.mp4\",BYTERANGE=\"810@0\"\n\
        #EXTINF:1.000000,\n#EXT-X-BYTERANGE:4081@810\nhls_iframes_single_fmp4.mp4\n\
        #EXTINF:1.000000,\n#EXT-X-BYTERANGE:5583@4891\nhls_iframes_single_fmp4.mp4\n\
        #EXTINF:1.000000,\n#EXT-X-BYTERANGE:5729@10474\nhls_iframes_single_fmp4.mp4\n#EXT-X-ENDLIST\n";
    let list = parse(fmp4).unwrap();
    let ranges: Vec<Option<(u64, u64)>> = list.segments.iter().map(|s| s.range).collect();
    assert_eq!(
        ranges,
        [Some((810, 4081)), Some((4891, 5583)), Some((10474, 5729))]
    );
    assert!(
        list.segments
            .iter()
            .all(|s| s.map.as_ref().and_then(|m| m.range) == Some((0, 810)))
    );
    let followed: Vec<bool> = list
        .segments
        .windows(2)
        .map(|p| p[0].is_followed_by(&p[1]))
        .collect();
    assert_eq!(followed, [true, true]);
}

/// FFmpeg 9.1's `hls-playlist-type-vod`, `hls-playlist-type-event` and
/// `hls-independent-segments` tests: what its HLS writer says of a whole
/// playlist is kept, and one that ends ends.
#[test]
fn what_ffmpeg_writes_of_a_whole_playlist_is_kept() {
    for kind in ["VOD", "EVENT"] {
        let text = format!(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:{kind}\n#EXTINF:1.000000,\na0.ts\n#EXT-X-ENDLIST\n"
        );
        let list = parse(&text).unwrap();
        assert!(list.ended, "{kind}");
        assert!(
            list.tags.contains(&format!("#EXT-X-PLAYLIST-TYPE:{kind}")),
            "{kind}"
        );
    }
    let independent = "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
        #EXT-X-INDEPENDENT-SEGMENTS\n#EXTINF:1.000000,\na0.ts\n";
    let list = parse(independent).unwrap();
    assert!(
        list.tags
            .iter()
            .any(|tag| tag == "#EXT-X-INDEPENDENT-SEGMENTS")
    );
    assert!(!list.ended, "no end: live");
}
