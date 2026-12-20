//! Casting Apple's HLS stream in `ignore/`.

use std::net::SocketAddr;

use stream_server::{CastRequest, Profile, Segments, Server, Source};

use super::super::Casting;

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
    let source = Source::Stream { url, live: false };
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
