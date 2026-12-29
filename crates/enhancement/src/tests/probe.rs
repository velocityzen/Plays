use ffmpeg::media::Type;

use super::*;
use crate::testing::{Layout, pq_media, profile_7_media};

/// Whether the enhancement layer of the video stream `index` of the file at
/// `path` adds to it, if it has one, the file read from its start again after.
fn adds(path: &std::path::Path, index: usize) -> Option<bool> {
    ffmpeg::init().unwrap();
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let adds = changes_picture(&mut input, index);
    let (_, packet) = input.packets().next().expect("from the start again");
    assert!(packet.pts().is_some_and(|pts| pts <= 0));
    adds
}

#[test]
fn a_full_enhancement_layer_adds_in_a_track_of_its_own_or_the_videos() {
    // The base layer second, where the enhancement layer has its own.
    assert_eq!(adds(&profile_7_media(Layout::TwoTracks), 1), Some(true));
    assert_eq!(adds(&profile_7_media(Layout::OneTrack), 0), Some(true));
}

#[test]
fn nothing_adds_without_an_enhancement_layer_there() {
    assert_eq!(
        adds(&profile_7_media(Layout::Missing), 0),
        None,
        "said, not there"
    );
    assert_eq!(adds(&profile_7_media(Layout::TwoTracks), 0), None, "itself");
    let pq = pq_media();
    let video = ffmpeg_safe::input_file(&pq)
        .unwrap()
        .streams()
        .best(Type::Video)
        .unwrap()
        .index();
    assert_eq!(adds(&pq, video), None, "HDR10 alone");
    assert_eq!(adds(&pq, 7), None, "no such stream");
}
