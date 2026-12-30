use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use ffmpeg_next as ffmpeg;
use url::Url;

use super::*;
use crate::testing::http;

const BASE: &str = "https://example.com/show/master.m3u8";

fn master(text: &str) -> hls::Master {
    hls::Master::parse(text, &Url::parse(BASE).unwrap()).unwrap()
}

/// The ladders to open the master playlist `text` in, from `BASE`.
fn ladders_of(text: &str, max_short_side: Option<u32>, switches: bool) -> Vec<Ladder> {
    ladders(&master(text), Reach::Network, max_short_side, switches)
}

/// The ladder to switch between the variants of the master playlist
/// `text` in, from `BASE`, first.
fn ladder(text: &str, max_short_side: Option<u32>) -> Ladder {
    ladders_of(text, max_short_side, true).remove(0)
}

/// The playlist each one-version ladder of `text` opens, in turn, named
/// as its address ends.
fn tried(text: &str, max_short_side: Option<u32>) -> Vec<String> {
    (ladders_of(text, max_short_side, false).iter())
        .inspect(|ladder| assert_eq!((ladder.versions.len(), ladder.start), (1, 0)))
        .map(|ladder| {
            ladder.versions[0]
                .playlist
                .replace("https://example.com/", "")
        })
        .collect()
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

/// The master playlist FFmpeg opens to play `MASTER`'s 1080p variant.
const LISTING_1080: &str = r#"#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="English",LANGUAGE="en",DEFAULT=YES,URI="https://example.com/show/high/en.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="high",NAME="Español",LANGUAGE="es",URI="https://example.com/elsewhere/es.m3u8"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="English",LANGUAGE="en",URI="https://cdn.example.net/subs/en.m3u8"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English",INSTREAM-ID="CC1"
#EXT-X-STREAM-INF:BANDWIDTH=6000000,CODECS="avc1.640028,mp4a.40.2",RESOLUTION=1920x1080,AUDIO="high",SUBTITLES="subs",CLOSED-CAPTIONS="cc"
https://example.com/1080/index.m3u8
"#;

#[test]
fn plays_the_variant_with_the_most_bandwidth_alone_with_its_renditions() {
    let ladder = &ladders_of(MASTER, None, false)[0];
    let version = &ladder.versions[0];
    assert_eq!(version.playlist, "https://example.com/1080/index.m3u8");
    assert_eq!(
        (version.bandwidth, version.short_side),
        (6_000_000, Some(1080))
    );
    assert_eq!(version.master, data_url(LISTING_1080));
    assert_eq!(
        ladder.renditions,
        [
            "https://example.com/show/high/en.m3u8",
            "https://example.com/elsewhere/es.m3u8",
            "https://cdn.example.net/subs/en.m3u8",
        ]
    );
}

#[test]
fn tries_the_variants_within_the_resolution_limit_the_lightest_last() {
    assert_eq!(
        tried(MASTER, None),
        [
            "1080/index.m3u8",
            "show/720/index.m3u8",
            "show/720/index.m3u8",
            "show/360/index.m3u8"
        ],
        "pictures alone"
    );
    // Of the two 720p variants, the one with the better sound first.
    let within = ladders_of(MASTER, Some(720), false);
    let bandwidths: Vec<u64> = within
        .iter()
        .map(|ladder| ladder.versions[0].bandwidth)
        .collect();
    assert_eq!(bandwidths, [2_200_000, 2_000_000, 500_000]);
    assert!(within[0].renditions[0].ends_with("high/en.m3u8"));
    assert!(within[1].renditions[0].ends_with("low/en.m3u8"));
}

#[test]
fn tries_the_smallest_picture_when_none_is_within_the_limit() {
    assert_eq!(tried(MASTER, Some(240)), ["show/360/index.m3u8"]);
}

#[test]
fn of_variants_alike_tries_the_first_listed_first() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nfirst.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nsecond.m3u8\n";
    assert_eq!(tried(master, None), ["show/first.m3u8", "show/second.m3u8"]);
}

#[test]
fn plays_sound_alone_only_when_theres_nothing_else() {
    let sound = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.5\"\nlow.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=256000,CODECS=\"ec-3\"\nhigh.m3u8\n";
    assert_eq!(tried(sound, None), ["show/high.m3u8", "show/low.m3u8"]);
    // A variant naming neither its size nor its codecs may have a picture.
    let unsaid = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"MP4A.40.2\"\nsound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000\nunsaid.m3u8\n";
    assert_eq!(tried(unsaid, None), ["show/unsaid.m3u8"]);
    // One giving its size has a picture, whatever its codecs leave out.
    let sized = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"mp4a.40.2\"\nsound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"mp4a.40.2\"\nsized.m3u8\n";
    assert_eq!(tried(sized, None), ["show/sized.m3u8"]);
}

#[test]
fn opens_no_variant_or_rendition_anywhere_but_http() {
    let local = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\nlow.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\nfile:///etc/high.m3u8\n";
    assert_eq!(tried(local, None), ["show/low.m3u8"]);
    assert_eq!(ladder(local, None).versions.len(), 1, "none to switch to");
    let sound = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",URI=\"file:///etc/en.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"b\"\nlow.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,AUDIO=\"a\"\nhigh.m3u8\n";
    assert_eq!(tried(sound, None), ["show/low.m3u8"]);
    let nowhere = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nrtmp://example.com/a\n";
    assert!(ladders_of(nowhere, None, true).is_empty());
}

#[test]
fn keeps_renditions_only_of_the_groups_the_variant_plays_with() {
    let master = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"one\",URI=\"a.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"a\",NAME=\"angle\",URI=\"angle.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,NAME=\"no group\",URI=\"nogroup.m3u8\"\n\
        #EXT-X-MEDIA:GROUP-ID=\"a\",NAME=\"no type\",URI=\"notype.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"b\"\nlow.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,AUDIO=\"a\"\nhigh.m3u8\n";
    let ladder = &ladders_of(master, None, false)[0];
    assert_eq!(ladder.renditions, ["https://example.com/show/a.m3u8"]);
    assert_eq!(
        ladder.versions[0].master,
        data_url(
            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"one\",URI=\"https://example.com/show/a.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2000,AUDIO=\"a\"\nhttps://example.com/show/high.m3u8\n"
        )
    );
}

#[test]
fn lists_a_variant_and_its_renditions_in_the_masters_order_as_ffmpeg_numbers_streams_by_it() {
    let master = "#EXTM3U\n#EXT-X-VERSION:6\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"a\",SUBTITLES=\"s\"\nv.m3u8\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"one\",URI=\"a.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"two\",URI=\"s.m3u8\"\n\
        #EXT-X-START:TIME-OFFSET=-12\n";
    assert_eq!(
        ladders_of(master, None, false)[0].versions[0].master,
        data_url(
            "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-START:TIME-OFFSET=-12\n\
             #EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"a\",SUBTITLES=\"s\"\nhttps://example.com/show/v.m3u8\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"one\",URI=\"https://example.com/show/a.m3u8\"\n\
             #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"two\",URI=\"https://example.com/show/s.m3u8\"\n"
        )
    );
}

#[test]
fn switches_between_the_variants_that_play_as_the_one_to_play() {
    let ladder = ladder(MASTER, None);
    let listed: Vec<(u64, Option<u32>, &str)> = (ladder.versions.iter())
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
    assert_eq!(ladder.versions[1].master, data_url(LISTING_1080));
    let tried: Vec<(usize, usize)> = (ladders_of(MASTER, None, true).iter())
        .map(|ladder| (ladder.versions.len(), ladder.start))
        .collect();
    assert_eq!(
        tried,
        [(2, 1), (2, 0), (2, 1), (2, 0)],
        "each starting at its own"
    );
}

#[test]
fn switches_only_within_the_resolution_limit() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=6000,RESOLUTION=1920x1080\n1080.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=3000,RESOLUTION=1280x720\n720.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000\nunsaid.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\n360.m3u8\n";
    let within_720 = ladder(master, Some(720));
    let playlists: Vec<&str> = (within_720.versions.iter())
        .map(|v| v.playlist.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(playlists, ["360.m3u8", "unsaid.m3u8", "720.m3u8"]);
    assert_eq!(within_720.start, 2, "the best within it");
    assert_eq!(ladder(master, Some(360)).start, 1, "a size unsaid may fit");
    assert_eq!(ladder(master, None).versions.len(), 4);
    let sized = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=6000,RESOLUTION=1920x1080\n1080.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1500,RESOLUTION=640x360\nbetter.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nlesser.m3u8\n";
    let none_fits = ladder(sized, Some(240));
    let bandwidths: Vec<u64> = none_fits.versions.iter().map(|v| v.bandwidth).collect();
    assert_eq!(bandwidths, [1000, 1500], "no bigger than the smallest");
    assert_eq!(none_fits.start, 1);
}

#[test]
fn switches_within_the_resolution_limit_alone_with_one_there() {
    assert_eq!(
        ladder(MASTER, Some(720)).versions.len(),
        1,
        "with the better sound"
    );
    assert_eq!(
        ladder(MASTER, Some(360)).versions.len(),
        1,
        "with the lesser sound"
    );
}

#[test]
fn switches_to_no_variant_that_plays_otherwise() {
    let master = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=3000,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\"\nbest.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2900,CODECS=\"hvc1.1.6.L93.B0,mp4a.40.2\",AUDIO=\"a\"\nhevc.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2800,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"b\"\nother-sound.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2700,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\",SUBTITLES=\"s\"\nsubtitled.m3u8\n\
        #EXT-X-STREAM-INF:CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"a\"\nno-bitrate.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2500,CODECS=\"avc1.4d401e,mp4a.40.2\",AUDIO=\"a\"\nalike.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2400,CODECS=\"MP4A.40.2,AVC1.4d401e\",AUDIO=\"a\"\nalike-written-otherwise.m3u8\n";
    let ladder = ladder(master, None);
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
fn switches_only_between_more_than_one_variant_with_a_picture_and_a_bitrate() {
    let alone = |text: &str| ladder(text, None).versions.len() == 1;
    let single = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n";
    assert!(alone(single));
    let sound = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,CODECS=\"mp4a.40.2\"\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,CODECS=\"mp4a.40.2\"\nb.m3u8\n";
    assert!(alone(sound), "sound alone");
    let unsaid = "#EXTM3U\n\
        #EXT-X-STREAM-INF:RESOLUTION=640x360\na.m3u8\n\
        #EXT-X-STREAM-INF:RESOLUTION=1280x720\nb.m3u8\n";
    assert!(alone(unsaid), "no bitrates");
    assert_eq!(ladder(unsaid, None).versions[0].bandwidth, 0);
    let half_said = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720,CODECS=\"avc1.4d401e\"\nb.m3u8\n";
    assert!(alone(half_said), "codecs said of one alone");
    let codecs_unsaid = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\na.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720\nb.m3u8\n";
    assert_eq!(ladder(codecs_unsaid, None).versions.len(), 2);
    let elsewhere = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nrtmp://example.com/a\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720\nb.m3u8\n";
    assert!(alone(elsewhere), "none other over HTTP");
    let defined = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"dir\",VALUE=\"v\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\n{$dir}/a.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2000\n{$dir}/b.m3u8\n";
    let ladder = ladder(defined, None);
    assert_eq!(
        ladder.versions[1].playlist,
        "https://example.com/show/v/b.m3u8"
    );
    assert_eq!(
        ladder.variables.get("dir"),
        Some("v"),
        "for its media playlists"
    );
}

#[test]
fn a_written_playlist_is_named_for_ffmpeg_last() {
    assert_eq!(
        data_url("#EXTM3U\nhigh.m3u8\n"),
        "data:application/vnd.apple.mpegurl,#EXTM3U\nhigh.m3u8\n# .m3u8"
    );
}

#[test]
fn an_address_names_a_playlist_or_a_media_file_by_its_extension() {
    let url = |url: &str| Url::parse(url).unwrap();
    assert!(names_playlist(&url("https://example.com/live/master.m3u8")));
    assert!(names_playlist(&url(
        "http://example.com/MASTER.M3U8?token=1"
    )));
    assert!(names_playlist(&url("https://example.com/list.m3u")));
    assert!(!names_playlist(&url("https://example.com/master.m3u8.mp4")));
    assert!(names_media(&url("https://example.com/movie.MKV?token=1")));
    assert!(names_media(&url("https://example.com/a.b/movie.mp4")));
    assert!(!names_media(&url("https://example.com/a.mp4/stream")));
    assert!(!names_media(&url("https://example.com/master.m3u8")));
    assert!(!names_media(&url("https://example.com/stream")));
}

#[test]
fn a_server_names_a_playlist_by_its_content_type_as_ffmpeg_takes_it() {
    for kind in [
        "application/vnd.apple.mpegurl",
        "Application/X-MpegURL; charset=utf-8",
        "audio/mpegurl",
        "audio/x-mpegurl",
    ] {
        assert!(is_playlist_type(kind), "{kind}");
    }
    for kind in ["video/mp4", "text/plain", "application/octet-stream", ""] {
        assert!(!is_playlist_type(kind), "{kind}");
    }
}

/// A server of what `made` makes at each path, and nothing else.
fn serving(made: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static) -> SocketAddr {
    ffmpeg::init().unwrap();
    http::serve_made(PathBuf::from("/nonexistent"), made)
}

/// What Plays reads of `url`, as a source.
fn read_at(url: &str) -> Result<Option<hls::Master>> {
    let read = read(
        &Source::Url(url.to_owned()),
        &Certificates::default(),
        || false,
    )?;
    Ok(read.map(|(master, reach)| {
        assert_eq!(reach, Reach::Network);
        master
    }))
}

const MEDIA: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\n0.ts\n#EXTINF:6,\n1.ts\n";

#[test]
fn a_master_playlist_is_read_by_its_address() {
    let server = serving(|path| (path == "/show/master.m3u8").then(|| MASTER.into()));
    let master = read_at(&format!("http://{server}/show/master.m3u8"))
        .unwrap()
        .unwrap();
    assert_eq!(master.variants.len(), 5);
    assert_eq!(
        master.variants[3].url.as_str(),
        format!("http://{server}/1080/index.m3u8")
    );
}

#[test]
fn a_media_playlist_is_read_as_the_one_version_of_its_own() {
    let server = serving(|path| (path == "/live/index.m3u8").then(|| MEDIA.into()));
    let url = format!("http://{server}/live/index.m3u8");
    let master = read_at(&url).unwrap().unwrap();
    let urls: Vec<&str> = master.variants.iter().map(|v| v.url.as_str()).collect();
    assert_eq!(urls, [url.as_str()]);
    let ladder = &ladders(&master, Reach::Network, None, true)[0];
    assert_eq!(
        (ladder.versions.len(), ladder.versions[0].bandwidth),
        (1, 0)
    );
    assert!(ladder.renditions.is_empty());
}

#[test]
fn a_playlist_its_server_says_is_one_is_read_whatever_its_address() {
    let server = serving(|path| (path == "/live/stream?id=7").then(|| MEDIA.into()));
    let master = read_at(&format!("http://{server}/live/stream?id=7")).unwrap();
    assert_eq!(master.map(|master| master.variants.len()), Some(1));
}

#[test]
fn what_is_no_playlist_is_left_for_ffmpeg_to_open() {
    let (server, asked) = http::serve_noting(crate::testing::root().join("crates"), None);
    ffmpeg::init().unwrap();
    assert!(
        read_at(&format!("http://{server}/media/Cargo.toml"))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        *asked.lock().unwrap(),
        ["/media/Cargo.toml"],
        "its server was asked"
    );
    assert!(
        read_at(&format!("http://{server}/media/movie.mp4"))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        asked.lock().unwrap().len(),
        1,
        "a media file's server isn't asked"
    );
    for elsewhere in [
        "rtsp://example.com/live.m3u8",
        "file:///tmp/a.m3u8",
        "not an address",
    ] {
        assert!(read_at(elsewhere).unwrap().is_none(), "{elsewhere}");
    }
}

/// A folder of this test's own, named `name`, holding `files`.
fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = crate::testing::test_folder(name);
    for (file, text) in files {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

/// What Plays reads of the file at `path`.
fn read_file_at(path: &std::path::Path) -> Result<Option<hls::Master>> {
    let read = read(
        &Source::File(path.to_owned()),
        &Certificates::default(),
        || false,
    )?;
    Ok(read.map(|(master, reach)| {
        assert_eq!(reach, Reach::Files);
        master
    }))
}

#[test]
fn a_playlist_on_disk_is_read_with_its_addresses_as_files() {
    let folder = folder(
        "ladder on disk",
        &[
            ("show/master.m3u8", MASTER),
            ("show/one.M3U8", MEDIA),
            ("show/two.m3u", MEDIA),
        ],
    );
    let master = read_file_at(&folder.join("show/master.m3u8"))
        .unwrap()
        .unwrap();
    let first = &master.variants[0].url;
    assert_eq!(first.scheme(), "file");
    assert_eq!(
        first.to_file_path().unwrap(),
        folder.join("show/360/index.m3u8"),
        "{first}"
    );
    let alone = read_file_at(&folder.join("show/one.M3U8"))
        .unwrap()
        .unwrap();
    let url = &alone.variants[0].url;
    assert_eq!(
        url.to_file_path().unwrap(),
        folder.join("show/one.M3U8"),
        "{url}"
    );
    // Named as a list of songs is, as FFmpeg reads HLS named so too.
    let named = read_file_at(&folder.join("show/two.m3u")).unwrap();
    assert!(named.is_some());
}

#[test]
fn a_file_is_hls_only_as_ffmpeg_finds_it() {
    let folder = folder(
        "ladder not hls",
        &[
            ("list.m3u", "#EXTM3U\n#EXTINF:-1,A song\nsong.mp3\n"),
            ("named.txt", MEDIA),
            ("movie.mp4", MEDIA),
        ],
    );
    std::fs::write(
        folder.join("latin.m3u8"),
        b"#EXTM3U\n#EXTINF:1,Caf\xe9\na.mp3\n",
    )
    .unwrap();
    for file in ["list.m3u", "named.txt", "movie.mp4", "latin.m3u8"] {
        assert!(
            read_file_at(&folder.join(file)).unwrap().is_none(),
            "{file}"
        );
    }
    let why = format!("{:#}", read_file_at(&folder.join("gone.m3u8")).unwrap_err());
    assert!(why.contains("could not read"), "{why}");
    let bad = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:soon,\na.ts\n";
    let folder = self::folder("ladder bad on disk", &[("bad.m3u8", bad)]);
    let why = format!("{:#}", read_file_at(&folder.join("bad.m3u8")).unwrap_err());
    assert!(why.contains("is not an HLS playlist Plays reads"), "{why}");
}

#[test]
fn a_playlist_on_disk_opens_only_files_and_one_on_the_network_only_http() {
    let master = master(
        "#EXTM3U\n\
         #EXT-X-STREAM-INF:BANDWIDTH=3000\nfile:///shows/high.m3u8\n\
         #EXT-X-STREAM-INF:BANDWIDTH=2000\nhttps://cdn.example.net/middle.m3u8\n\
         #EXT-X-STREAM-INF:BANDWIDTH=1000\nfile:///shows/low.m3u8\n",
    );
    let opened = |reach| -> Vec<String> {
        (ladders(&master, reach, None, true).iter())
            .inspect(|ladder| assert_eq!(ladder.reach, reach))
            .map(|ladder| ladder.versions[ladder.start].playlist.clone())
            .collect()
    };
    assert_eq!(
        opened(Reach::Files),
        ["file:///shows/high.m3u8", "file:///shows/low.m3u8"]
    );
    assert_eq!(
        opened(Reach::Network),
        ["https://cdn.example.net/middle.m3u8"]
    );
    let switches = &ladders(&master, Reach::Files, None, true)[0];
    assert_eq!(switches.versions.len(), 2, "between files alone");
}

#[test]
fn a_playlist_that_will_not_read_says_why() {
    let server = serving(|path| match path {
        "/bad.m3u8" => Some(b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:soon,\na.ts\n".to_vec()),
        "/html.m3u8" => Some(b"<html>not here</html>".to_vec()),
        "/binary.m3u8" => Some(vec![0xff, 0xfe, 0x00]),
        "/long.m3u8" => Some(format!("#EXTM3U\n{}", "#EXT-X-X\n".repeat(150_000)).into_bytes()),
        _ => None,
    });
    let why = |path: &str| {
        format!(
            "{:#}",
            read_at(&format!("http://{server}{path}")).unwrap_err()
        )
    };
    let bad = why("/bad.m3u8");
    assert!(bad.contains("is not an HLS playlist Plays reads"), "{bad}");
    assert!(
        bad.contains("a segment that is not one: #EXTINF:soon,"),
        "{bad}"
    );
    assert!(why("/html.m3u8").contains("not an HLS playlist"));
    assert!(why("/binary.m3u8").contains("is not text"));
    assert!(why("/long.m3u8").contains("too long for a playlist"));
    assert!(why("/gone.m3u8").contains("could not open"));
}
