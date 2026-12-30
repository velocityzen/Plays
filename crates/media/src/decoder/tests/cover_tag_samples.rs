//! A sound file put in `ignore/`.

use ffmpeg::format::stream::Disposition;

use super::*;
use crate::certificates::Certificates;
use crate::source::Source;
use crate::testing::ignored;

#[test]
fn an_m4as_cover_that_ffmpeg_passes_over_is_read_and_decoded() {
    let Some(path) = sound_tagged_with_a_jpeg_typed_0() else {
        return;
    };
    // FFmpeg makes no stream of it.
    let input = super::super::open_input(
        &Source::File(path.clone()),
        &Certificates::default(),
        None,
        || false,
    )
    .unwrap();
    assert!(is_mp4(input.format().name()));
    assert!(
        input
            .streams()
            .all(|stream| !stream.disposition().contains(Disposition::ATTACHED_PIC))
    );

    let (codec, picture) = read(&mut File::open(&path).unwrap()).unwrap();
    assert_eq!((codec, picture.len()), (codec::Id::MJPEG, 162_792));
    let size = |cover: Arc<RenderImage>| {
        let size = cover.size(0);
        (size.width.0, size.height.0)
    };
    let cover = open(&path, None, Look::default()).unwrap().unwrap();
    assert_eq!(size(cover.image), (500, 500));
    // Kept as the tag holds it, for a speaker.
    assert_eq!(&cover.coded[..], &picture[..]);
    // Scaled down as video is.
    let cover = open(&path, Some(100), Look::default()).unwrap().unwrap();
    assert_eq!(size(cover.image), (100, 100));
}

/// An M4A whose JPEG cover, 500 by 500, is tagged as of type 0.
fn sound_tagged_with_a_jpeg_typed_0() -> Option<std::path::PathBuf> {
    ignored("01 Рэп больше не кал.m4a")
}
