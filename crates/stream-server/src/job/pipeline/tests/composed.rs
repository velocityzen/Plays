use enhancement::testing::{Layout, profile_7_media};
use ffmpeg::{codec, ffi};

use super::*;

/// The peak the test RPU's master was graded on, which a composed frame
/// says, where the base layer says 1,000 nits.
const MASTERED: f32 = 4000.0;

/// The rate the test files' frames come at.
const TEN_A_SECOND: Option<Rational> = Some(Rational(10, 1));

/// The file laid out so, opened, and its video's index.
fn opened(layout: Layout) -> (Input, usize) {
    crate::init();
    let input = ffmpeg_safe::input_file(&profile_7_media(layout)).unwrap();
    let video = match layout {
        Layout::TwoTracks => 1,
        Layout::OneTrack | Layout::Missing => 0,
    };
    (input, video)
}

/// Each frame of the video of `input`, its packets read in order and given
/// to `composed` as a job gives them, and its frames decoded from its own:
/// as `composed` makes them ready, from `from` seconds.
fn ready(mut input: Input, video: usize, composed: &mut Composed, from: f64) -> Vec<frame::Video> {
    let parameters = input.stream(video).unwrap().parameters();
    let mut decoder = codec::Context::from_parameters(parameters)
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut ready = Vec::new();
    let decoded = |decoder: &mut ffmpeg::decoder::Video| {
        let mut frames = Vec::new();
        let mut frame = frame::Video::empty();
        while decoder.receive_frame(&mut frame).is_ok() {
            frames.push(std::mem::replace(&mut frame, frame::Video::empty()));
        }
        frames
    };
    for (stream, packet) in input.packets() {
        composed.read(&packet, stream.index(), video);
        if stream.index() == video {
            decoder.send_packet(&packet).unwrap();
            ready.extend(composed.compose(decoded(&mut decoder), false, from));
        }
    }
    decoder.send_eof().unwrap();
    ready.extend(composed.compose(decoded(&mut decoder), true, from));
    ready
}

/// The middle of the picture's luma, in 10-bit codes.
fn luma(frame: &frame::Video) -> u16 {
    let (data, stride) = ffmpeg_safe::plane(frame, 0).unwrap();
    let (x, y) = (frame.width() as usize / 2, frame.height() as usize / 2);
    let at = stride * y + 2 * x;
    let code = u16::from_le_bytes([data[at], data[at + 1]]);
    if frame.format() == ffmpeg::format::Pixel::P010LE {
        code >> 6
    } else {
        code
    }
}

/// Whether `frame` is composed: at the master's peak.
fn is_composed(frame: &frame::Video) -> bool {
    hdr::peak_nits(frame) == Some(MASTERED)
}

#[test]
fn composes_each_frame_of_a_layer_in_a_track_of_its_own_or_the_videos() {
    for layout in [Layout::TwoTracks, Layout::OneTrack] {
        let (input, video) = opened(layout);
        let mut composed = Composed::of(&input, video, TEN_A_SECOND).unwrap();
        let (base, _) = opened(Layout::Missing);
        let mut alone = Composed::of(&base, 0, TEN_A_SECOND).unwrap();
        let bases = ready(base, 0, &mut alone, f64::NEG_INFINITY);
        let frames = ready(input, video, &mut composed, f64::NEG_INFINITY);
        assert_eq!(frames.len(), 10, "{layout:?}");
        for (at, (frame, base)) in frames.iter().zip(&bases).enumerate() {
            assert!(is_composed(frame), "{layout:?}: frame {at}");
            assert_eq!(frame.timestamp(), base.timestamp());
            // A quarter higher, give or take the layer's sixteenth.
            let raised = i32::from(luma(frame)) - i32::from(luma(base));
            assert!(
                (256 - 40..=256 + 40).contains(&raised),
                "{layout:?}: frame {at} raised {raised}"
            );
        }
    }
}

#[test]
fn frames_before_the_start_go_as_they_are() {
    let (input, video) = opened(Layout::OneTrack);
    let time_base = f64::from(input.stream(video).unwrap().time_base());
    let mut composed = Composed::of(&input, video, TEN_A_SECOND).unwrap();
    // The sixth frame's time, at ten a second.
    let frames = ready(input, video, &mut composed, 0.5);
    assert_eq!(frames.len(), 10);
    for frame in &frames {
        let shown = frame.timestamp().unwrap() as f64 * time_base;
        assert_eq!(is_composed(frame), shown >= 0.5 - EPSILON, "at {shown}");
    }
}

#[test]
fn frames_whose_enhancement_layer_is_missing_go_as_they_are() {
    let (input, video) = opened(Layout::Missing);
    let mut composed = Composed::of(&input, video, TEN_A_SECOND).expect("it says it has one");
    let frames = ready(input, video, &mut composed, f64::NEG_INFINITY);
    assert_eq!(frames.len(), 10);
    assert!(frames.iter().all(|frame| !is_composed(frame)));
}

/// A frame of nothing at `time`, as a decoder makes it.
fn at(time: i64) -> frame::Video {
    let mut frame = frame::Video::empty();
    // SAFETY: writing a field of a valid frame.
    unsafe { (*frame.as_mut_ptr()).best_effort_timestamp = time };
    frame
}

#[test]
fn frames_wait_for_their_enhancement_layer_while_few_do() {
    let (input, video) = opened(Layout::TwoTracks);
    let mut composed = Composed::of(&input, video, TEN_A_SECOND).unwrap();
    let waiting: Vec<frame::Video> = (0..MOST_WAITING as i64).map(at).collect();
    assert!(
        composed.compose(waiting, false, 0.0).is_empty(),
        "none read"
    );
    // One more, and the first goes as it is.
    let ready = composed.compose(vec![at(MOST_WAITING as i64)], false, 0.0);
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].timestamp(), Some(0));
    // At the end, all of them.
    let ready = composed.compose(Vec::new(), true, 0.0);
    let times: Vec<_> = ready.iter().filter_map(|frame| frame.timestamp()).collect();
    assert_eq!(times, (1..=MOST_WAITING as i64).collect::<Vec<_>>());
    // A frame of no time goes as it is.
    let mut none = frame::Video::empty();
    // SAFETY: as above.
    unsafe { (*none.as_mut_ptr()).best_effort_timestamp = ffi::AV_NOPTS_VALUE };
    assert_eq!(composed.compose(vec![none], false, 0.0).len(), 1);
}
