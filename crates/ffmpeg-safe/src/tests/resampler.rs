use ffmpeg_next::format::Sample;
use ffmpeg_next::format::sample::Type;
use ffmpeg_next::{ChannelLayout, Dictionary, frame};

use super::Resampler;
use crate::Layout;
use crate::layout::tests::frame_with;

const FORMAT: Sample = Sample::I16(Type::Packed);
const RATE: u32 = 48_000;

/// A frame of `samples` in the layout FFmpeg reads from `name`, its
/// first channel all 1000, its second all -1000.
fn sound_of(name: &str, samples: usize) -> frame::Audio {
    let mut frame = frame_with(name, samples);
    frame.set_rate(RATE);
    for pair in frame.plane_mut::<(i16, i16)>(0) {
        *pair = (1000, -1000);
    }
    frame
}

/// A resampler of what's in `name`'s layout to stereo at `rate`.
fn resampler_of(name: &str, rate: u32) -> Resampler {
    let input = (FORMAT, Layout::of(&mut sound_of(name, 16)), RATE);
    Resampler::new(
        input,
        (FORMAT, ChannelLayout::STEREO, rate),
        Dictionary::new(),
    )
    .unwrap()
}

/// Sound in an uncommon order, its right channel first, is taken in that
/// order, long after the frame and layout it was made of are gone, and
/// what it takes is said as a layout of its own.
#[test]
fn a_resampler_keeps_the_layout_it_takes_and_takes_sound_in_it() {
    let mut resampler = resampler_of("FR+FL", RATE);
    let taken = (FORMAT, Layout::of(&mut frame_with("FR+FL", 16)), RATE);
    assert_eq!(resampler.input(), &taken);
    assert_eq!(resampler.output_rate(), RATE);
    let mut output = frame::Audio::new(FORMAT, 64, ChannelLayout::STEREO);
    resampler.run(&sound_of("FR+FL", 16), &mut output).unwrap();
    assert_eq!(output.samples(), 16);
    let stereo = output.plane::<(i16, i16)>(0);
    assert!(
        stereo.iter().all(|&pair| pair == (-1000, 1000)),
        "{stereo:?}"
    );
}

/// Sound in another layout than it takes isn't, and isn't what it takes.
#[test]
fn a_resampler_takes_no_sound_but_in_its_layout() {
    let mut resampler = resampler_of("FR+FL", 44_100);
    assert_eq!(resampler.output_rate(), 44_100);
    let other = (FORMAT, Layout::of(&mut frame_with("FL+FR", 16)), RATE);
    assert_ne!(resampler.input(), &other);
    let mut output = frame::Audio::new(FORMAT, 64, ChannelLayout::STEREO);
    let ran = resampler.run(&sound_of("FL+FR", 16), &mut output);
    assert_eq!(ran.err(), Some(ffmpeg_next::Error::InputChanged));
}

/// What a resampler holds back, changing the rate, is given as it's
/// flushed, till all it was given is; one not changing it holds nothing
/// back.
#[test]
fn what_a_resampler_holds_is_given_as_it_is_flushed() {
    let mut resampler = resampler_of("FR+FL", 44_100);
    let mut output = frame::Audio::new(FORMAT, 2048, ChannelLayout::STEREO);
    resampler
        .run(&sound_of("FR+FL", 1024), &mut output)
        .unwrap();
    let mut given = output.samples();
    assert!(resampler.delay().is_some(), "some held back");
    for _ in 0..10 {
        let mut flushed = frame::Audio::new(FORMAT, 2048, ChannelLayout::STEREO);
        resampler.flush(&mut flushed).unwrap();
        given += flushed.samples();
    }
    // 1024 samples at 48 kHz are 940.8 at 44.1.
    assert!((940..=941).contains(&given), "{given} given");

    let mut resampler = resampler_of("FR+FL", RATE);
    let mut output = frame::Audio::new(FORMAT, 2048, ChannelLayout::STEREO);
    resampler
        .run(&sound_of("FR+FL", 1024), &mut output)
        .unwrap();
    assert_eq!(output.samples(), 1024);
    assert!(resampler.delay().is_none(), "none held back");
}
