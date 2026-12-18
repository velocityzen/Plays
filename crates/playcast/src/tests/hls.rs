use super::*;

fn base() -> Url {
    Url::parse("http://192.0.2.1:8080/cast/7/master.m3u8").unwrap()
}

/// A master playlist as the stream server writes one: the cast's own
/// version first, then a lighter one, with subtitles.
const MASTER: &str = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n\
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English, SDH\",LANGUAGE=\"en\",\
DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"subs.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=24000000,CODECS=\"hvc1.2.4.L153.B0,ec-3\",\
RESOLUTION=3840x2160,FRAME-RATE=23.976,VIDEO-RANGE=PQ,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE\n\
video.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=6000000,CODECS=\"avc1.640028,mp4a.40.2\",\
RESOLUTION=1920x1080,FRAME-RATE=23.976,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE\n\
1/video.m3u8\n";

#[test]
fn a_master_playlist_lists_its_versions_lightest_first() {
    assert!(is_master(MASTER));
    let master = master(MASTER, &base()).unwrap();
    let [light, heavy] = &master.versions[..] else {
        panic!("{master:?}")
    };
    assert_eq!(
        light.url.as_str(),
        "http://192.0.2.1:8080/cast/7/1/video.m3u8"
    );
    assert_eq!(light.bandwidth, 6_000_000);
    assert_eq!(light.codecs.as_deref(), Some("avc1.640028,mp4a.40.2"));
    assert_eq!(light.resolution, Some((1920, 1080)));
    assert_eq!(light.range, None);
    assert_eq!(
        heavy.url.as_str(),
        "http://192.0.2.1:8080/cast/7/video.m3u8"
    );
    assert_eq!(heavy.frame_rate, Some(23.976));
    assert_eq!(heavy.range.as_deref(), Some("PQ"));
    assert_eq!(
        master.subtitles,
        [Subtitles {
            url: Url::parse("http://192.0.2.1:8080/cast/7/subs.m3u8").unwrap(),
            name: "English, SDH".into(),
            language: Some("en".into()),
        }]
    );
}

#[test]
fn a_vod_playlist_lists_its_segments_after_its_init_segment() {
    let text = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:6\n\
        #EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n\
        #EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:6.006,\n0.m4s\n#EXTINF:4.500,\n1.m4s\n\
        #EXT-X-ENDLIST\n";
    assert!(!is_master(text));
    let media = media(text, &base()).unwrap();
    assert_eq!(
        media.init.as_ref().map(Url::as_str),
        Some("http://192.0.2.1:8080/cast/7/init.mp4")
    );
    let named: Vec<_> = media
        .segments
        .iter()
        .map(|segment| (segment.url.path(), segment.sequence, segment.duration))
        .collect();
    assert_eq!(
        named,
        [("/cast/7/0.m4s", 0, 6.006), ("/cast/7/1.m4s", 1, 4.5)]
    );
    assert_eq!(media.target, 6.0);
    assert!(media.ended);
    assert!((media.duration() - 10.506).abs() < 1e-9);
}

/// A live playlist slides: its segments count on from its media sequence,
/// and it grows till it ends.
#[test]
fn a_live_playlist_counts_from_its_media_sequence_and_has_not_ended() {
    let text = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:3\n\
        #EXT-X-MEDIA-SEQUENCE:41\n#EXT-X-INDEPENDENT-SEGMENTS\n\
        #EXTINF:2.000,\n41.ts\n#EXTINF:2.000,\n42.ts\n";
    let media = media(text, &base()).unwrap();
    assert_eq!(media.init, None);
    let sequences: Vec<_> = media
        .segments
        .iter()
        .map(|segment| segment.sequence)
        .collect();
    assert_eq!(sequences, [41, 42]);
    assert!(!media.ended);
}

#[test]
fn a_playlist_that_does_not_parse_says_why() {
    let cases = [
        ("", Error::NotAPlaylist),
        ("<html>not found</html>", Error::NotAPlaylist),
        ("#EXTM3U\n", Error::NoVersion),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:CODECS=\"avc1\"\nvideo.m3u8\n",
            Error::NoVersion,
        ),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\n",
            Error::NoVersion,
        ),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nhttp://[::1\n",
            Error::BadUri("http://[::1".into()),
        ),
    ];
    for (text, error) in cases {
        assert_eq!(master(text, &base()), Err(error), "{text:?}");
    }
    let media_cases = [
        ("#EXTM3U\n#EXTINF:abc,\n0.ts\n", "#EXTINF:abc,"),
        ("#EXTM3U\n#EXTINF:-1,\n0.ts\n", "#EXTINF:-1,"),
        ("#EXTM3U\n#EXTINF:2.0,\n", "#EXTINF:2.0,"),
    ];
    for (text, line) in media_cases {
        assert_eq!(
            media(text, &base()),
            Err(Error::BadSegment(line.into())),
            "{text:?}"
        );
    }
}

/// Quoted values keep their commas and equals signs; unquoted ones end at
/// a comma.
#[test]
fn attributes_part_at_commas_outside_quotes() {
    let attributes = attributes_of("A=1,B=\"x,y=z\",C=two, D=\"open");
    assert_eq!(
        attributes,
        [("A", "1"), ("B", "x,y=z"), ("C", "two"), ("D", "open")]
    );
}
