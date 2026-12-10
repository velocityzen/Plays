use std::path::PathBuf;
use std::sync::Arc;

use ffmpeg::ffi;

use ::subtitles::SubtitleStyle;

use super::*;
use crate::media::Source;

/// The video re-encoded is given the rate its frames come at as the probe
/// takes it: none where it isn't plausible.
#[test]
fn encodes_video_at_its_plausible_frame_rate() {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4");
    let mut input = crate::media::open(&Source::File(path), Arc::default()).unwrap();
    let index = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .unwrap()
        .index();
    let copied = VideoPlan::Copy {
        stream: index,
        codec: crate::VideoCodec::H264,
        dolby_vision: false,
    };
    let mut rate = |average: (i32, i32), guessed: (i32, i32)| {
        let ratio = |(num, den)| ffi::AVRational { num, den };
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open, and these plain numbers.
        unsafe {
            (*stream.as_mut_ptr()).avg_frame_rate = ratio(average);
            (*stream.as_mut_ptr()).r_frame_rate = ratio(guessed);
        }
        let (_, _, _, rate) = stream_details(&input, &copied).unwrap();
        rate.map(f64::from)
    };
    assert_eq!(rate((25, 1), (50, 1)), Some(25.0));
    assert_eq!(rate((0, 0), (30, 1)), Some(30.0));
    assert_eq!(rate((0, 0), (90_000, 1)), None);
}

/// Bitmap subtitles drawn in go as the media's style has them, whichever
/// way they're read; text ones are drawn as their own drawing says.
#[test]
fn bitmaps_drawn_in_go_as_the_medias_style_has_them() {
    crate::init();
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-dvdsub.mkv");
    let source = Source::File(path.clone());
    let input = crate::media::open(&source, Arc::default()).unwrap();
    let index = input
        .streams()
        .best(ffmpeg::media::Type::Subtitle)
        .unwrap()
        .index();
    let high = SubtitleStyle {
        position: 0.3,
        ..SubtitleStyle::default()
    };
    let coding = Coding::of(None, 480);
    let ycbcr = YCbCr {
        matrix: ::subtitles::Matrix::Bt709,
        full_range: false,
    };
    for subtitles in [
        SubtitleSource::Track(index),
        SubtitleSource::Forced(index),
        SubtitleSource::Bitmaps {
            path: path.clone(),
            stream: index,
            forced: false,
        },
    ] {
        let mut media = crate::job::tests::copied_in("clip-dvdsub.mkv", 1.0);
        media.plan.subtitles = Some(subtitles.clone());
        media.subtitle_style = high.clone();
        let (overlay, text) = drawn_in(&media, &input, ((720, 480), ycbcr), coding, 0.0);
        assert!(text.is_none(), "{subtitles:?}");
        assert_eq!(overlay.expect("drawn in").style(), &high, "{subtitles:?}");
    }
    // None drawn in for a file of text, nor where there are none.
    let mut media = crate::job::tests::copied_in("clip-dvdsub.mkv", 1.0);
    media.subtitle_style = high;
    let (overlay, text) = drawn_in(&media, &input, ((720, 480), ycbcr), coding, 0.0);
    assert!(overlay.is_none() && text.is_none());
}
