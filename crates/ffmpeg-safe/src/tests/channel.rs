use ffmpeg_next::format::Sample;
use ffmpeg_next::format::sample::Type;
use ffmpeg_next::{ChannelLayout, frame};

use super::only_channel;
use crate::Layout;

const SAMPLES: usize = 100;

/// 5.1 in `format`, each byte of which is its place in its plane.
fn sound(format: Sample) -> frame::Audio {
    let mut frame = frame::Audio::new(format, SAMPLES, ChannelLayout::_5POINT1);
    frame.set_rate(48_000);
    for plane in 0..frame.planes() {
        for (at, byte) in frame.data_mut(plane).iter_mut().enumerate() {
            *byte = (at % 250) as u8 + 1;
        }
    }
    frame
}

#[test]
fn one_channel_is_as_it_was_and_the_others_are_silent() {
    for kind in [Type::Planar, Type::Packed] {
        for (format, width, silence) in [
            (Sample::U8(kind), 1, 0x80),
            (Sample::I16(kind), 2, 0),
            (Sample::I32(kind), 4, 0),
            (Sample::F32(kind), 4, 0),
            (Sample::F64(kind), 8, 0),
        ] {
            let mut whole = sound(format);
            let mut one = only_channel(&whole, 2).unwrap();
            assert_eq!(
                (one.format(), one.samples(), one.rate()),
                (format, SAMPLES, 48_000)
            );
            assert_eq!(Layout::of(&mut one), Layout::of(&mut whole));
            for plane in 0..one.planes() {
                let (channels, bytes) = match kind {
                    Type::Planar => (1, SAMPLES * width),
                    Type::Packed => (6, SAMPLES * 6 * width),
                };
                for at in 0..bytes {
                    let channel = at / width % channels + plane;
                    let is = one.data(plane)[at];
                    let want = if channel == 2 {
                        whole.data(plane)[at]
                    } else {
                        silence
                    };
                    assert_eq!(is, want, "{format:?}: byte {at} of plane {plane}");
                }
            }
        }
    }
}

#[test]
fn a_frame_with_no_such_channel_or_no_sound_is_refused() {
    let whole = sound(Sample::F32(Type::Planar));
    assert!(only_channel(&whole, 5).is_ok());
    assert!(only_channel(&whole, 6).is_err());
    assert!(only_channel(&frame::Audio::empty(), 0).is_err());
}
