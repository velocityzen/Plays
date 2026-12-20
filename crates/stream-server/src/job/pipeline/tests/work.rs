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
    let mut input = crate::media::Opener::default()
        .open(&Source::File(path), Arc::default())
        .unwrap();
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
    let input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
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

/// The frames a `Kept` keeps of those at `times`, by their places in it.
fn kept(kept: &mut Kept, times: impl IntoIterator<Item = f64>) -> Vec<usize> {
    let times: Vec<f64> = times.into_iter().collect();
    (0..times.len())
        .filter(|&at| kept.keeps(times[at]))
        .collect()
}

/// Halved from 60 frames a second to 30, every other frame is kept, the
/// first of each 30th of a second from the media's start: from 0.5 s,
/// where it starts there. Times up to a fifth of a frame off keep the
/// same frames.
#[test]
fn keeps_a_frame_of_each_two_by_their_times() {
    let sixtieths = |from: f64| (0..12).map(move |frame| from + f64::from(frame) / 60.0);
    let even: Vec<usize> = (0..12).step_by(2).collect();
    assert_eq!(kept(&mut Kept::new(30.0, 0.0), sixtieths(0.0)), even);
    assert_eq!(kept(&mut Kept::new(30.0, 0.5), sixtieths(0.5)), even);
    let off = (0..12).map(|frame| {
        let jitter = if frame % 3 == 0 { 0.2 } else { -0.2 };
        (f64::from(frame) + jitter) / 60.0
    });
    assert_eq!(kept(&mut Kept::new(30.0, 0.0), off), even);
}

/// A job from anywhere keeps its first frame, then those a job from the
/// start keeps, whatever its first frame was.
#[test]
fn a_job_from_anywhere_keeps_what_one_from_the_start_does() {
    let from = |first: u32| (first..first + 8).map(|frame| f64::from(frame) / 60.0);
    // From frame 7: 7, then 8, 10, 12 and 14, as from the start.
    assert_eq!(kept(&mut Kept::new(30.0, 0.0), from(7)), [0, 1, 3, 5, 7]);
    assert_eq!(kept(&mut Kept::new(30.0, 0.0), from(8)), [0, 2, 4, 6]);
}

/// Video at 59.94 frames a second halved keeps every other frame for an
/// hour and more, its times' rounding never adding up.
#[test]
fn keeps_every_other_frame_of_ntsc_video_for_hours() {
    let mut kept = Kept::new(30_000.0 / 1001.0, 0.0);
    for frame in 0..500_000_u32 {
        let time = f64::from(frame) * 1001.0 / 60_000.0;
        assert_eq!(kept.keeps(time), frame % 2 == 0, "frame {frame}");
    }
}

/// A rate halved is exact, as a ratio: none where it isn't known, or
/// halving it would overflow.
#[test]
fn halves_a_rate_as_a_ratio() {
    let ratio = |rate: Option<Rational>| rate.map(|rate| (rate.numerator(), rate.denominator()));
    let ntsc = Some(Rational::new(60_000, 1001));
    assert_eq!(ratio(halved_rate(ntsc, 0)), Some((60_000, 1001)));
    assert_eq!(ratio(halved_rate(ntsc, 2)), Some((60_000, 4004)));
    assert_eq!(ratio(halved_rate(None, 1)), None);
    let huge = Some(Rational::new(1, i32::MAX / 2 + 1));
    assert_eq!(ratio(halved_rate(huge, 1)), None);
}
