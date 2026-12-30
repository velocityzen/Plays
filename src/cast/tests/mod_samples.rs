//! Casting Apple's HLS stream in `ignore/`.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use stream_server::{Cast, CastRequest, Profile, Segments, Server, Source, VideoPlan};

use super::super::Casting;
use super::get;

/// The packets of a stream, in turn: when each shows and is decoded, in the
/// stream's time base, and its bytes.
type Packets = Vec<(Option<i64>, Option<i64>, Vec<u8>)>;

/// The packets in an MPEG-TS `segment`, by stream. A job that made what's
/// before it counts its packets on from there, and mixes its streams as they
/// came, so the same segment isn't the same bytes from another job.
fn packets(segment: &[u8]) -> BTreeMap<usize, Packets> {
    let folder = media::testing::test_folder("cast packets");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("segment.ts");
    std::fs::write(&path, segment).unwrap();
    let mut packets = BTreeMap::<_, Packets>::new();
    for (stream, packet) in ffmpeg_safe::input_file(&path).unwrap().packets() {
        let bytes = packet.data().unwrap_or_default().to_vec();
        let of_stream = packets.entry(stream.index()).or_default();
        of_stream.push((packet.pts(), packet.dts(), bytes));
    }
    packets
}

/// Apple's stream on disk, with a master playlist of the test's own that
/// names its lighter version by a variable, which FFmpeg's reader can't:
/// the app's stream server casts it, opening it as Plays does, and a
/// server that opens with FFmpeg doesn't.
#[test]
fn the_stream_server_casts_hls_that_ffmpeg_alone_cannot_read() {
    let Some(master) = media::testing::ignored("hls/apple-bipbop-fmp4/master.m3u8") else {
        return;
    };
    let version = master.parent().unwrap().join("v2");
    let folder = media::testing::test_folder("cast apple");
    std::fs::create_dir_all(folder.join("v2")).unwrap();
    for name in ["prog_index.m3u8", "main.mp4"] {
        std::fs::copy(version.join(name), folder.join("v2").join(name)).unwrap();
    }
    let defined = folder.join("defined.m3u8");
    let listed = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"version\",VALUE=\"v2\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=541052,RESOLUTION=480x270,CODECS=\"avc1.640015\"\n\
        {$version}/prog_index.m3u8\n";
    std::fs::write(&defined, listed).unwrap();
    let request = || {
        let profile = Profile {
            files: Vec::new(),
            hls: Some(Segments::Fmp4),
            ..Profile::default()
        };
        CastRequest::new(Source::File(defined.clone()), profile)
    };
    let here = SocketAddr::from(([127, 0, 0, 1], 0));

    let casting = Casting::local(Vec::new());
    let cast = casting.server.add(request(), here).unwrap();
    let info = cast.media();
    let sizes: Vec<_> = (info.streams.iter())
        .filter_map(|stream| info.video(stream.index))
        .map(|video| (video.width, video.height))
        .collect();
    assert_eq!(sizes, [(480, 270)]);
    casting.server.remove(&cast);

    let by_ffmpeg = Server::on(here).add(request(), here).map(|cast| cast.url());
    assert!(by_ffmpeg.is_err(), "{by_ffmpeg:?}");

    // Over HTTP too.
    let at = media::testing::http::serve(folder.clone(), None);
    let url = format!("http://{at}/defined.m3u8");
    let source = Source::Stream {
        url,
        certificate: None,
        live: false,
    };
    let profile = Profile {
        files: Vec::new(),
        hls: Some(Segments::Fmp4),
        ..Profile::default()
    };
    let cast = casting
        .server
        .add(CastRequest::new(source, profile), here)
        .unwrap();
    assert_eq!(cast.media().container, stream_server::Container::Hls);
    casting.server.remove(&cast);
}

/// What's at `url` of the server's.
fn fetched(url: &str) -> Vec<u8> {
    let (status, body) = get(url);
    assert_eq!(status, 200, "{url}: {}", String::from_utf8_lossy(&body));
    body
}

/// Apple's `stream` in `ignore/`, served over HTTP and cast to a TV that
/// plays HLS of MPEG-TS: the server, the cast, the address its segments are
/// at, and each path asked for. None where it isn't there.
fn cast_apple(stream: &str) -> Option<(Casting, Cast, String, media::testing::http::Asked)> {
    let master = media::testing::ignored(&format!("hls/{stream}/master.m3u8"))?;
    let folder = master.parent().unwrap().to_path_buf();
    let (at, asked) = media::testing::http::serve_noting(folder, None);
    let url = format!("http://{at}/master.m3u8");
    let profile = Profile {
        files: Vec::new(),
        hls: Some(Segments::Ts),
        // It's served the stream, not told where it is.
        fetches_urls: false,
        ..Profile::default()
    };
    let request = CastRequest::new(
        Source::Stream {
            url,
            certificate: None,
            live: false,
        },
        profile,
    );
    let casting = Casting::local(Vec::new());
    let here = SocketAddr::from(([127, 0, 0, 1], 0));
    let cast = casting.server.add(request, here).unwrap();
    let copied = matches!(cast.plan().video, Some(VideoPlan::Copy { .. }));
    assert!(copied, "{:?}", cast.plan());
    let base = cast.url().rsplit_once('/').unwrap().0.to_owned();
    Some((casting, cast, base, asked))
}

/// How many times `asked` has a path ending with `path`.
fn times(asked: &media::testing::http::Asked, path: &str) -> usize {
    let asked = asked.lock().unwrap();
    asked.iter().filter(|asked| asked.ends_with(path)).count()
}

/// A stream whose playlist says that its segments start with keyframes is
/// cast once two of them came, to see that they do: the TV is told of all of
/// it at once. Whichever segment the TV asks for, and however it goes back,
/// none of the stream is downloaded twice.
#[test]
fn a_stream_is_cast_from_what_its_playlist_lists_and_downloaded_once() {
    let Some((casting, cast, base, asked)) = cast_apple("apple-bipbop-fmp4") else {
        return;
    };
    // What says how to read each, and the first two segments of the picture.
    assert_eq!(times(&asked, "v4/main.mp4"), 3, "{asked:?}");
    let playlist = String::from_utf8(fetched(&format!("{base}/video.m3u8"))).unwrap();
    assert_eq!(playlist.matches("#EXTINF:6.0").count(), 5, "{playlist}");
    assert!(playlist.ends_with("#EXT-X-ENDLIST\n"), "{playlist}");
    let of = |segment: usize| fetched(&format!("{base}/{segment}.ts"));
    let fourth = of(3);
    // Neither the third, nor all before it to find where it is.
    let video = times(&asked, "v4/main.mp4");
    assert!((4..=5).contains(&video), "{video}: {asked:?}");
    // The last too before it goes back: a job told to stop while it reads a
    // segment breaks off its download, and the next asks for the rest.
    for segment in [4, 0, 4, 1, 2] {
        assert!(!of(segment).is_empty(), "{segment}");
    }
    let (before, again) = (packets(&fourth), packets(&of(3)));
    assert_eq!(before.len(), 2, "its picture and its sound");
    assert!(before == again, "made again as before");
    assert_eq!(times(&asked, "v4/main.mp4"), 1 + 5, "{asked:?}");
    assert_eq!(times(&asked, "a1/main.mp4"), 1 + 5, "{asked:?}");
    assert_eq!(times(&asked, "v2/main.mp4"), 0, "its best version alone");
    casting.server.remove(&cast);
}

/// A stream whose segments don't start with keyframes is cut where reading
/// it finds them, each part downloaded once for that and for the TV.
#[test]
fn a_stream_read_for_its_keyframes_is_downloaded_once() {
    let Some((casting, cast, base, asked)) = cast_apple("apple-bipbop-ts") else {
        return;
    };
    let mut segment = 0;
    let listed = loop {
        let playlist = String::from_utf8(fetched(&format!("{base}/video.m3u8"))).unwrap();
        let count = playlist.matches("#EXTINF").count();
        if playlist.contains("#EXT-X-ENDLIST") && segment == count {
            break count;
        }
        // Those listed so far: a segment is made only once it's found.
        while segment < count {
            assert!(!fetched(&format!("{base}/{segment}.ts")).is_empty());
            segment += 1;
        }
    };
    assert_eq!(listed, 5);
    for segment in ["0.ts", "1.ts", "2.ts"] {
        let path = format!("gear2/fileSequence{segment}");
        assert_eq!(times(&asked, &path), 1, "{path}: {asked:?}");
    }
    casting.server.remove(&cast);
}
