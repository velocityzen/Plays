use url::Url;

use super::{Ladder, attributes, data_url, is_playlist, one_variant, versions};

const BASE: &str = "https://example.com/show/master.m3u8";

/// The master playlist `text` cut down, from `BASE`.
fn cut(text: &str, max_short_side: Option<u32>) -> Option<String> {
    one_variant(text, &Url::parse(BASE).unwrap(), max_short_side)
}

/// The variants of the master playlist `text` to switch between, from
/// `BASE`.
fn ladder(text: &str, max_short_side: Option<u32>) -> Option<Ladder> {
    versions(text, &Url::parse(BASE).unwrap(), max_short_side)
}

/// A master playlist like a streaming service's: one picture in three
/// sizes, the middle one twice with sound of two qualities, and a variant
/// with sound alone.
const MASTER: &str = r#"#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="low",NAME="English",LANGUAGE="en",URI="low/en.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="English",LANGUAGE="en",DEFAULT=YES,URI="high/en.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="Español",LANGUAGE="es",URI="/elsewhere/es.m3u8"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="English",LANGUAGE="en",URI="https://cdn.example.net/subs/en.m3u8"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English",INSTREAM-ID="CC1"

#EXT-X-STREAM-INF:BANDWIDTH=500000,CODECS="avc1.64001f,mp4a.40.5",RESOLUTION=640x360,AUDIO="low",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
360/index.m3u8
#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=200000,RESOLUTION=640x360,URI="360/iframes.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=2000000,CODECS="avc1.64001f,mp4a.40.5",RESOLUTION=1280x720,AUDIO="low",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
720/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2200000,CODECS="avc1.64001f,mp4a.40.2",RESOLUTION=1280x720,AUDIO="high",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
720/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=6000000,CODECS="avc1.640028,mp4a.40.2",RESOLUTION=1920x1080,AUDIO="high",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
../1080/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=9000000,CODECS="mp4a.40.2"
sound/index.m3u8
"#;

#[test]
fn plays_the_variant_with_the_most_bandwidth_alone() {
    let cut = cut(MASTER, None).unwrap();
    assert_eq!(
        cut,
        r#"#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="English",LANGUAGE="en",DEFAULT=YES,URI="https://example.com/show/high/en.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="Español",LANGUAGE="es",URI="https://example.com/elsewhere/es.m3u8"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="English",LANGUAGE="en",URI="https://cdn.example.net/subs/en.m3u8"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English",INSTREAM-ID="CC1"

#EXT-X-STREAM-INF:BANDWIDTH=6000000,CODECS="avc1.640028,mp4a.40.2",RESOLUTION=1920x1080,AUDIO="high",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
https://example.com/1080/index.m3u8
"#
    );
}

#[test]
fn plays_the_best_variant_within_the_resolution_limit() {
    let cut = cut(MASTER, Some(720)).unwrap();
    // Of the two 720p variants, the one with the better sound.
    assert!(
        cut.contains("BANDWIDTH=2200000,")
            && cut.contains("\nhttps://example.com/show/720/index.m3u8\n"),
        "{cut}"
    );
    assert!(
        !cut.contains("BANDWIDTH=2000000,") && !cut.contains("1080"),
        "{cut}"
    );
    assert!(
        cut.contains("high/en.m3u8") && !cut.contains("low/en.m3u8"),
        "{cut}"
    );
}

#[test]
fn plays_the_smallest_picture_when_none_is_within_the_limit() {
    let cut = cut(MASTER, Some(240)).unwrap();
    assert!(cut.contains("RESOLUTION=640x360,"), "{cut}");
    assert!(
        !cut.contains("1280x720") && !cut.contains("1920x1080"),
        "{cut}"
    );
}

#[test]
fn of_variants_alike_plays_the_first() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\n\
        first.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\n\
        second.m3u8\n";
    let cut = cut(master, None).unwrap();
    assert!(
        cut.contains("first.m3u8") && !cut.contains("second"),
        "{cut}"
    );
}

#[test]
fn plays_sound_alone_only_when_theres_nothing_else() {
    let sound = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.5\"\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=256000,CODECS=\"ec-3\"\n\
        high.m3u8\n";
    let high = cut(sound, None).unwrap();
    assert!(
        high.contains("high.m3u8") && !high.contains("low.m3u8"),
        "{high}"
    );

    // A variant naming neither its size nor its codecs may have a picture;
    // codecs are named in any case.
    let unsaid = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"MP4A.40.2\"\n\
        sound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000\n\
        unsaid.m3u8\n";
    let picture = cut(unsaid, None).unwrap();
    assert!(
        picture.contains("unsaid.m3u8") && !picture.contains("sound.m3u8"),
        "{picture}"
    );
}

#[test]
fn a_variant_whose_codecs_or_size_say_so_has_a_picture() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"mp4a.40.2\"\n\
        sound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000,CODECS=\"hvc1.2.4.L123.B0,mp4a.40.2\"\n\
        picture.m3u8\n";
    let picture = cut(master, None).unwrap();
    assert!(
        picture.contains("picture.m3u8") && !picture.contains("sound.m3u8"),
        "{picture}"
    );

    // One giving its size has a picture, whatever its codecs leave out.
    let sized = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"mp4a.40.2\"\n\
        sound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"mp4a.40.2\"\n\
        sized.m3u8\n";
    let picture = cut(sized, None).unwrap();
    assert!(
        picture.contains("sized.m3u8") && !picture.contains("sound.m3u8"),
        "{picture}"
    );
}

#[test]
fn is_left_alone_unless_a_master_playlist_lists_more_than_one_variant() {
    let media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nsegment0.ts\n#EXT-X-ENDLIST\n";
    assert_eq!(cut(media, None), None);
    let one = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nonly.m3u8\n";
    assert_eq!(cut(one, None), None);
    assert_eq!(cut("", None), None);
    // Variants listed in what doesn't start as a playlist does.
    let headless = "#EXT-X-STREAM-INF:BANDWIDTH=1000\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\nb.m3u8\n";
    assert_eq!(cut(headless, None), None);
    assert!(cut(&format!("#EXTM3U\n{headless}"), None).is_some());
    assert_eq!(
        cut(&format!("not a playlist\n#EXTM3U\n{headless}"), None),
        None
    );
}

#[test]
fn takes_a_playlist_written_with_a_byte_order_mark_and_crlf() {
    let master = "\u{feff}#EXTM3U\r\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\r\n\
        low.m3u8\r\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\r\n\
        high.m3u8\r\n";
    let cut = cut(master, None).unwrap();
    assert!(
        cut.contains("\nhttps://example.com/show/high.m3u8\n"),
        "{cut}"
    );
    assert!(!cut.contains("low.m3u8"), "{cut}");
}

#[test]
fn takes_a_variants_playlist_from_the_next_line_naming_one() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\n\
        \n\
        # a comment\n\
        high.m3u8\n";
    assert_eq!(
        cut(master, None).unwrap(),
        "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\n\
        \n\
        # a comment\n\
        https://example.com/show/high.m3u8\n"
    );
}

#[test]
fn is_left_alone_when_it_cant_be_cut_as_it_is() {
    // Variables in its addresses.
    let defines = "#EXTM3U\n\
        #EXT-X-DEFINE:NAME=\"host\",VALUE=\"https://cdn.example.net\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\n\
        {$host}/low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\n\
        {$host}/high.m3u8\n";
    assert_eq!(cut(defines, None), None);
    // A variant naming no playlist.
    let unnamed = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\n";
    assert_eq!(cut(unnamed, None), None);
    // The one to play somewhere other than HTTP.
    let local = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\n\
        file:///etc/high.m3u8\n";
    assert_eq!(cut(local, None), None);
    // Its sound somewhere other than HTTP.
    let sound = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",URI=\"file:///etc/en.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"a\"\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,AUDIO=\"a\"\n\
        high.m3u8\n";
    assert_eq!(cut(sound, None), None);
}

#[test]
fn keeps_renditions_only_of_the_groups_the_variant_plays_with() {
    let master = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"one\",URI=\"a.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"a\",NAME=\"angle\",URI=\"angle.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,NAME=\"no group\",URI=\"nogroup.m3u8\"\n\
        #EXT-X-MEDIA:GROUP-ID=\"a\",NAME=\"no type\",URI=\"notype.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"b\"\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,AUDIO=\"a\"\n\
        high.m3u8\n";
    let cut = cut(master, None).unwrap();
    assert!(cut.contains("show/a.m3u8"), "{cut}");
    // Of another type, though of a group of the same name.
    assert!(!cut.contains("angle"), "{cut}");
    assert!(!cut.contains("nogroup") && !cut.contains("notype"), "{cut}");
}

#[test]
fn reads_attributes_as_written() {
    assert_eq!(
        attributes(
            r#"BANDWIDTH=1000,CODECS="avc1.64001f,mp4a.40.2",RESOLUTION=640x360,NAME="a=b""#
        ),
        [
            ("BANDWIDTH", "1000"),
            ("CODECS", r#""avc1.64001f,mp4a.40.2""#),
            ("RESOLUTION", "640x360"),
            ("NAME", r#""a=b""#),
        ]
    );
    // A quote left open runs to the end.
    assert_eq!(
        attributes(r#"NAME="open,TYPE=AUDIO"#),
        [("NAME", r#""open,TYPE=AUDIO"#)]
    );
    assert!(attributes("").is_empty());
}

#[test]
fn reads_only_playlists_over_http() {
    let playlist = |url: &str| is_playlist(&Url::parse(url).unwrap());
    assert!(playlist("https://example.com/live/master.m3u8"));
    assert!(playlist("http://example.com/MASTER.M3U8?token=1"));
    assert!(playlist("https://example.com/list.m3u"));
    assert!(!playlist("https://example.com/movie.mp4"));
    assert!(!playlist("https://example.com/master.m3u8.mp4"));
    assert!(!playlist("rtsp://example.com/master.m3u8"));
}

#[test]
fn a_cut_playlist_is_named_for_ffmpeg_last() {
    let url = data_url("#EXTM3U\nhigh.m3u8\n");
    assert_eq!(
        url,
        "data:application/vnd.apple.mpegurl,#EXTM3U\nhigh.m3u8\n# .m3u8"
    );
}

#[test]
fn switches_between_the_variants_that_play_as_the_one_to_play() {
    let ladder = ladder(MASTER, None).unwrap();
    let listed: Vec<(u64, Option<u32>, &str)> = ladder
        .versions
        .iter()
        .map(|v| (v.bandwidth, v.short_side, v.playlist.as_str()))
        .collect();
    // With the better sound, as the one to play: lightest first.
    assert_eq!(
        listed,
        [
            (
                2_200_000,
                Some(720),
                "https://example.com/show/720/index.m3u8"
            ),
            (6_000_000, Some(1080), "https://example.com/1080/index.m3u8"),
        ]
    );
    assert_eq!(ladder.start, 1);
    assert_eq!(
        ladder.renditions,
        [
            "https://example.com/show/high/en.m3u8",
            "https://example.com/elsewhere/es.m3u8",
            "https://cdn.example.net/subs/en.m3u8",
        ]
    );
    assert_eq!(
        ladder.versions[1].master,
        data_url(&cut(MASTER, None).unwrap())
    );
    assert_eq!(
        ladder.versions[0].master,
        data_url(&cut(MASTER, Some(720)).unwrap())
    );
}

#[test]
fn switches_only_within_the_resolution_limit() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=6000,RESOLUTION=1920x1080\n1080.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=3000,RESOLUTION=1280x720\n720.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\nunsaid.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\n360.m3u8\n";
    let within_720 = ladder(master, Some(720)).unwrap();
    let playlists: Vec<&str> = (within_720.versions.iter())
        .map(|v| v.playlist.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(playlists, ["360.m3u8", "unsaid.m3u8", "720.m3u8"]);
    assert_eq!(within_720.start, 2, "the best within it");
    assert_eq!(
        ladder(master, Some(360)).unwrap().start,
        1,
        "a size unsaid may fit"
    );
    assert_eq!(ladder(master, None).unwrap().versions.len(), 4);
    let sized = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=6000,RESOLUTION=1920x1080\n1080.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1500,RESOLUTION=640x360\nbetter.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nlesser.m3u8\n";
    let none_fits = ladder(sized, Some(240)).unwrap();
    let bandwidths: Vec<u64> = none_fits.versions.iter().map(|v| v.bandwidth).collect();
    assert_eq!(bandwidths, [1000, 1500], "no bigger than the smallest");
    assert_eq!(none_fits.start, 1);
}

#[test]
fn switches_within_the_resolution_limit_alone_with_one_there() {
    assert_eq!(ladder(MASTER, Some(720)), None, "with the better sound");
    assert_eq!(ladder(MASTER, Some(360)), None, "with the lesser sound");
}

#[test]
fn switches_to_no_variant_that_plays_otherwise() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=3000,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\"\n\
        best.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2900,CODECS=\"hvc1.1.6.L93.B0,mp4a.40.2\",AUDIO=\"a\"\n\
        hevc.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2800,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"b\"\n\
        other-sound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2700,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\",SUBTITLES=\"s\"\n\
        subtitled.m3u8\n\
        #EXT-X-STREAM-INF:CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\"\n\
        no-bitrate.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2500,CODECS=\"avc1.4d401e,mp4a.40.2\",AUDIO=\"a\"\n\
        alike.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2400,CODECS=\"MP4A.40.2,AVC1.4d401e\",AUDIO=\"a\"\n\
        alike-written-otherwise.m3u8\n";
    let ladder = ladder(master, None).unwrap();
    let playlists: Vec<&str> = ladder
        .versions
        .iter()
        .map(|v| v.playlist.as_str())
        .collect();
    assert_eq!(
        playlists,
        [
            "https://example.com/show/alike-written-otherwise.m3u8",
            "https://example.com/show/alike.m3u8",
            "https://example.com/show/best.m3u8",
        ]
    );
    assert_eq!(ladder.start, 2);
}

#[test]
fn switches_only_between_more_than_one_variant_with_a_picture() {
    let single = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n";
    assert_eq!(ladder(single, None), None);
    let sound = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,CODECS=\"mp4a.40.2\"\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,CODECS=\"mp4a.40.2\"\nb.m3u8\n";
    assert_eq!(ladder(sound, None), None, "sound alone");
    let unsaid = "#EXTM3U\n\
        #EXT-X-STREAM-INF:RESOLUTION=640x360\na.m3u8\n\
        #EXT-X-STREAM-INF:RESOLUTION=1280x720\nb.m3u8\n";
    assert_eq!(ladder(unsaid, None), None, "no bitrates");
    let half_said = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720,CODECS=\"avc1.4d401e\"\nb.m3u8\n";
    assert_eq!(ladder(half_said, None), None, "codecs said of one alone");
    let codecs_unsaid = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720\nb.m3u8\n";
    assert_eq!(ladder(codecs_unsaid, None).unwrap().versions.len(), 2);
    let elsewhere = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nrtmp://example.com/a\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720\nb.m3u8\n";
    assert_eq!(ladder(elsewhere, None), None, "one anywhere but HTTP");
    let defined = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"a\",VALUE=\"b\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\na.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2000\nb.m3u8\n";
    assert_eq!(ladder(defined, None), None);
}
