//! Casting to Chromecast that re-encodes, which needs a hardware encoder.

use super::casting_to_chromecast::{cast, last, start};

use chromecast::fake::{FakeDevice, Kind};
use gpui::TestAppContext;

use super::casting::block;
use crate::media::tracks::TrackKind;
use crate::testing::{self};

#[gpui::test]
fn a_bitmap_subtitle_file_is_drawn_into_the_video_it_casts(cx: &mut TestAppContext) {
    if !stream_server::testing::encodes_here(stream_server::VideoCodec::H264, false) {
        return;
    }
    let dir = crate::files::test_folder("chromecast-sup");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("clip.mp4");
    std::fs::copy(testing::fixture("clip.mp4"), &file).unwrap();
    let shape = ((100, 400), (200, 20));
    let sup = subtitles::testing::pgs_shown((720, 480), shape, false, (0.2, 1.0));
    std::fs::write(dir.join("clip.sup"), sup).unwrap();
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, file.to_str().unwrap(), true);
    let view = block(window, &cx);
    let pictures = view.read_with(&cx, |view, _| {
        let info = view.player().info().unwrap();
        info.tracks(TrackKind::Subtitle)
            .find(|track| track.file.is_some())
            .map(|track| track.index)
            .expect("the .sup beside it")
    });
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(pictures), cx);
    });
    cast(&mut cx, &tv);
    let media = last(&tv, "LOAD")["media"].clone();
    let url = media["contentId"].as_str().unwrap();
    assert!(
        url.ends_with("master.m3u8"),
        "an MP4 it'd send as it is re-encoded to draw them in: {url}"
    );
    assert!(
        media["tracks"].as_array().is_none_or(Vec::is_empty),
        "no text beside it: {media}"
    );
}
