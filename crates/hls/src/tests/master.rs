use url::Url;

use super::*;

fn base() -> Url {
    Url::parse("https://example.com/show/master.m3u8").unwrap()
}

/// A master playlist like a streaming service's: one picture in three
/// sizes, the middle one twice with sound of two qualities, a variant with
/// sound alone, and pictures alone to seek through.
const MASTER: &str = r#"#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="low",NAME="English",LANGUAGE="en",URI="low/en.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="English",LANGUAGE="en",DEFAULT=YES,URI="high/en.m3u8"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="English, SDH",LANGUAGE="en",URI="https://cdn.example.net/subs/en.m3u8"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English",INSTREAM-ID="CC1"

#EXT-X-STREAM-INF:BANDWIDTH=500000,CODECS="avc1.64001f,mp4a.40.5",RESOLUTION=640x360,AUDIO="low",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
360/index.m3u8
#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=200000,RESOLUTION=640x360,URI="360/iframes.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=2200000,CODECS="avc1.64001f,mp4a.40.2",RESOLUTION=1280x720,FRAME-RATE=23.976,AUDIO="high",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
720/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=6000000,CODECS="hvc1.2.4.L123.B0,mp4a.40.2",RESOLUTION=1920x1080,VIDEO-RANGE=PQ,AUDIO="high",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
../1080/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=9000000,CODECS="mp4a.40.2"
sound/index.m3u8
"#;

#[test]
fn it_lists_each_variant_as_written_with_its_playlist_made_whole() {
    assert!(is_master(MASTER));
    let master = Master::parse(MASTER, &base()).unwrap();
    let urls: Vec<&str> = master.variants.iter().map(|v| v.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://example.com/show/360/index.m3u8",
            "https://example.com/show/720/index.m3u8",
            "https://example.com/1080/index.m3u8",
            "https://example.com/show/sound/index.m3u8",
        ],
        "in order, pictures alone to seek through left out"
    );
    let [small, middle, large, sound] = &master.variants[..] else {
        panic!("{master:?}")
    };
    assert_eq!(small.bandwidth(), Some(500_000));
    assert_eq!(small.codecs(), ["avc1.64001f", "mp4a.40.5"]);
    assert_eq!(small.resolution(), Some((640, 360)));
    assert_eq!(small.short_side(), Some(360));
    assert_eq!(small.group("AUDIO"), Some("low"));
    assert_eq!(
        (small.frame_rate(), middle.frame_rate()),
        (None, Some(23.976))
    );
    assert_eq!(
        (middle.video_range(), large.video_range()),
        (None, Some("PQ"))
    );
    assert_eq!(sound.resolution(), None);
    assert_eq!(master.tags, ["#EXT-X-INDEPENDENT-SEGMENTS"]);
}

#[test]
fn it_lists_each_rendition_with_its_playlist_made_whole() {
    let master = Master::parse(MASTER, &base()).unwrap();
    let renditions: Vec<_> = (master.renditions.iter())
        .map(|r| {
            (
                r.kind(),
                r.group(),
                r.attributes.get("NAME"),
                r.attributes.get("LANGUAGE"),
                r.url.as_ref().map(Url::as_str),
            )
        })
        .collect();
    assert_eq!(
        renditions,
        [
            (
                Some("AUDIO"),
                Some("low"),
                Some("English"),
                Some("en"),
                Some("https://example.com/show/low/en.m3u8")
            ),
            (
                Some("AUDIO"),
                Some("high"),
                Some("English"),
                Some("en"),
                Some("https://example.com/show/high/en.m3u8")
            ),
            (
                Some("SUBTITLES"),
                Some("subs"),
                Some("English, SDH"),
                Some("en"),
                Some("https://cdn.example.net/subs/en.m3u8")
            ),
            (
                Some("CLOSED-CAPTIONS"),
                Some("cc"),
                Some("English"),
                None,
                None
            ),
        ]
    );
}

#[test]
fn each_variant_and_rendition_knows_where_it_is_listed_as_ffmpeg_numbers_their_streams() {
    let master = Master::parse(
        "#EXTM3U\n#EXT-X-VERSION:6\n\
         #EXT-X-STREAM-INF:BANDWIDTH=2,AUDIO=\"a\"\nhigh.m3u8\n\
         #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"en\",URI=\"en.m3u8\"\n\
         #EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=1,URI=\"iframes.m3u8\"\n\
         #EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\n\
         #EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID=\"cc\",NAME=\"cc\",INSTREAM-ID=\"CC1\"\n\
         low.m3u8\n",
        &base(),
    )
    .unwrap();
    let variants: Vec<usize> = master.variants.iter().map(|v| v.listed).collect();
    let renditions: Vec<usize> = master.renditions.iter().map(|r| r.listed).collect();
    // A variant is listed at its playlist's line, where FFmpeg takes it.
    assert_eq!((variants, renditions), (vec![0, 3], vec![1, 2]));
}

#[test]
fn a_variant_with_sound_alone_says_so_by_its_size_and_codecs() {
    let variant = |attributes: &str| Variant {
        url: base(),
        attributes: Attributes::parse(attributes),
        listed: 0,
    };
    assert!(variant("BANDWIDTH=1,CODECS=\"mp4a.40.2\"").is_sound_only());
    assert!(
        variant("BANDWIDTH=1,CODECS=\"MP4A.40.2,ec-3\"").is_sound_only(),
        "named in any case"
    );
    assert!(!variant("BANDWIDTH=1,CODECS=\"hvc1.2.4.L123.B0,mp4a.40.2\"").is_sound_only());
    assert!(
        !variant("BANDWIDTH=1,RESOLUTION=640x360,CODECS=\"mp4a.40.2\"").is_sound_only(),
        "a size says it has a picture"
    );
    assert!(
        !variant("BANDWIDTH=1").is_sound_only(),
        "saying neither, it may have one"
    );
}

#[test]
fn a_variant_plays_as_another_with_codecs_of_the_same_kinds_and_groups() {
    let variant = |attributes: &str| Variant {
        url: base(),
        attributes: Attributes::parse(attributes),
        listed: 0,
    };
    let one = variant("CODECS=\"avc1.64001f,mp4a.40.5\",AUDIO=\"a\"");
    assert!(one.plays_as(&variant("CODECS=\"mp4a.40.2,AVC1.640028\",AUDIO=\"a\"")));
    assert!(!one.plays_as(&variant("CODECS=\"hvc1.1,mp4a.40.5\",AUDIO=\"a\"")));
    assert!(!one.plays_as(&variant("CODECS=\"avc1.64001f,mp4a.40.5\",AUDIO=\"b\"")));
    assert!(!one.plays_as(&variant("CODECS=\"avc1.64001f,mp4a.40.5\"")));
    assert!(
        !one.plays_as(&variant("AUDIO=\"a\"")),
        "one saying no codecs"
    );
    assert!(variant("").plays_as(&variant("")));
}

#[test]
fn a_variant_plays_with_the_renditions_of_the_groups_it_names() {
    let master = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"one\",URI=\"a.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"a\",NAME=\"angle\",URI=\"angle.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,NAME=\"no group\",URI=\"nogroup.m3u8\"\n\
        #EXT-X-MEDIA:GROUP-ID=\"a\",NAME=\"no type\",URI=\"notype.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,AUDIO=\"a\"\n\
        high.m3u8\n";
    let master = Master::parse(master, &base()).unwrap();
    let variant = &master.variants[0];
    let with: Vec<bool> = master
        .renditions
        .iter()
        .map(|r| variant.plays_with(r))
        .collect();
    assert_eq!(with, [true, false, false, false]);
}

#[test]
fn it_takes_a_playlist_written_with_a_byte_order_mark_crlf_and_comments() {
    let master = "\u{feff}#EXTM3U\r\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\r\n\
        \r\n\
        # a comment\r\n\
        low.m3u8\r\n";
    let master = Master::parse(master, &base()).unwrap();
    assert_eq!(
        master.variants[0].url.as_str(),
        "https://example.com/show/low.m3u8"
    );
}

#[test]
fn its_variables_are_replaced_and_kept_for_its_media_playlists() {
    let text = "#EXTM3U\n\
        #EXT-X-DEFINE:NAME=\"host\",VALUE=\"https://cdn.example.net\"\n\
        #EXT-X-DEFINE:QUERYPARAM=\"token\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"en\",URI=\"{$host}/en.m3u8?t={$token}\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"a\"\n\
        {$host}/low.m3u8?t={$token}\n";
    let url = Url::parse("https://example.com/master.m3u8?token=xyz").unwrap();
    let master = Master::parse(text, &url).unwrap();
    assert_eq!(
        master.variants[0].url.as_str(),
        "https://cdn.example.net/low.m3u8?t=xyz"
    );
    let rendition = master.renditions[0].url.as_ref().map(Url::as_str);
    assert_eq!(rendition, Some("https://cdn.example.net/en.m3u8?t=xyz"));
    assert_eq!(
        master.variables.get("host"),
        Some("https://cdn.example.net")
    );
}

#[test]
fn a_playlist_that_is_not_a_master_one_says_why() {
    let cases = [
        ("", Error::NotAPlaylist),
        ("<html>not found</html>", Error::NotAPlaylist),
        (
            "#EXT-X-STREAM-INF:BANDWIDTH=1\na.m3u8\n",
            Error::NotAPlaylist,
        ),
        ("#EXTM3U\n", Error::NoVariant),
        ("#EXTM3U\n#EXTINF:6,\na.ts\n", Error::NoVariant),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\n",
            Error::BadTag("#EXT-X-STREAM-INF:BANDWIDTH=1000".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n#EXT-X-STREAM-INF:BANDWIDTH=2\nb.m3u8\n",
            Error::BadTag("#EXT-X-STREAM-INF:BANDWIDTH=1".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nhttp://[::1\n",
            Error::BadUri("http://[::1".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\n{$host}/a.m3u8\n",
            Error::Undefined("host".into()),
        ),
        (
            "#EXTM3U\n#EXT-X-DEFINE:NAME=\"a\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\na.m3u8\n",
            Error::BadDefine("NAME=\"a\"".into()),
        ),
    ];
    for (text, error) in cases {
        assert_eq!(Master::parse(text, &base()), Err(error), "{text:?}");
    }
    let long = format!(
        "#EXTM3U\n#EXT-X-DEFINE:NAME=\"v\",VALUE=\"{}\"\n{}",
        "x".repeat(16 << 10),
        "#EXT-X-STREAM-INF:BANDWIDTH=1\n{$v}\n".repeat(1025)
    );
    assert_eq!(
        Master::parse(&long, &base()),
        Err(Error::TooLong("v".into()))
    );
    assert!(!is_master("#EXTM3U\n#EXTINF:6,\na.ts\n"));
}

/// FFmpeg 9.1's `hls-shared-renditions-demux` test's master playlist
/// (`tests/fate/demux.mak`): two variants of one playlist, with sound and
/// subtitles of one group name, the sound in the variants' own segments.
#[test]
fn variants_of_one_playlist_share_their_renditions_as_ffmpeg_reads_them() {
    let text = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"g\",NAME=\"German\",LANGUAGE=\"de\",URI=\"hls-shared-renditions-s.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"g\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES\n\
        #EXT-X-STREAM-INF:BANDWIDTH=64000,AUDIO=\"g\",SUBTITLES=\"g\"\n\
        hls-shared-renditions-a.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=128000,AUDIO=\"g\",SUBTITLES=\"g\"\n\
        hls-shared-renditions-a.m3u8\n";
    let master = Master::parse(text, &base()).unwrap();
    let [low, high] = &master.variants[..] else {
        panic!("{master:?}")
    };
    assert_eq!(low.url, high.url);
    assert_eq!(
        (low.bandwidth(), high.bandwidth()),
        (Some(64_000), Some(128_000))
    );
    assert!(low.plays_as(high));
    for variant in [low, high] {
        let with: Vec<bool> = master
            .renditions
            .iter()
            .map(|r| variant.plays_with(r))
            .collect();
        assert_eq!(with, [true, true]);
    }
    let urls: Vec<Option<&str>> = master
        .renditions
        .iter()
        .map(|r| r.url.as_ref().map(Url::as_str))
        .collect();
    assert_eq!(
        urls,
        [
            Some("https://example.com/show/hls-shared-renditions-s.m3u8"),
            None
        ],
        "the sound in the variants' own segments"
    );
}

/// FFmpeg 9.1's `hls-webvtt-demux` test's master playlist: one variant,
/// with subtitles of their own.
#[test]
fn a_variant_plays_with_subtitles_of_their_own_as_ffmpeg_reads_them() {
    let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"en\",URI=\"hls-webvtt-s.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=64000,SUBTITLES=\"s\"\nhls-webvtt-a.m3u8\n";
    let master = Master::parse(text, &base()).unwrap();
    assert_eq!(master.variants.len(), 1);
    assert!(master.variants[0].plays_with(&master.renditions[0]));
    assert_eq!(master.renditions[0].kind(), Some("SUBTITLES"));
    assert_eq!(master.start, None);
}
