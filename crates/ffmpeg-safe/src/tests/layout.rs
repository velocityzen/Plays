use std::ffi::CString;

use ffmpeg_next::format::Sample;
use ffmpeg_next::format::sample::Type;
use ffmpeg_next::{ChannelLayout, ffi, frame};

use super::Layout;

/// A frame of two channels whose layout FFmpeg reads from `name`.
fn frame_of(name: &str) -> frame::Audio {
    frame_with(name, 16)
}

/// A frame of `samples` of two channels whose layout FFmpeg reads from
/// `name`.
pub(crate) fn frame_with(name: &str, samples: usize) -> frame::Audio {
    let mut frame = frame::Audio::new(Sample::I16(Type::Packed), samples, ChannelLayout::STEREO);
    let name = CString::new(name).unwrap();
    // SAFETY: the frame is valid, and its layout its own to replace.
    unsafe {
        let layout = &mut (*frame.as_mut_ptr()).ch_layout;
        ffi::av_channel_layout_uninit(layout);
        assert_eq!(ffi::av_channel_layout_from_string(layout, name.as_ptr()), 0);
    }
    frame
}

#[test]
fn a_layout_in_an_uncommon_order_outlives_its_frame() {
    let mut frame = frame_of("FR+FL");
    let layout = Layout::of(&mut frame);
    drop(frame);
    assert_eq!(format!("{layout:?}"), "2 channels (FR+FL)");
    assert_eq!(layout, Layout::of(&mut frame_of("FR+FL")));
    assert_ne!(layout, Layout::of(&mut frame_of("FL+FR")));
}

#[test]
fn the_usual_layout_is_known_for_as_many_channels_as_have_one() {
    for (channels, name) in [(1, "mono"), (2, "stereo"), (6, "5.1"), (8, "7.1")] {
        assert_eq!(format!("{:?}", Layout::usual(channels)), name);
    }
    assert_eq!(Layout::usual(2), Layout::of(&mut frame_of("stereo")));
    for channels in [0, 9, u16::MAX] {
        let unknown = format!("{channels} channels");
        assert_eq!(format!("{:?}", Layout::usual(channels)), unknown);
    }
}

#[test]
fn a_frame_with_no_layout_is_given_the_usual_one() {
    let mut frame = frame_of("2C");
    let layout = Layout::of(&mut frame);
    assert_eq!(format!("{layout:?}"), "stereo");
    // SAFETY: the frame is valid.
    let given = unsafe { (*frame.as_ptr()).ch_layout };
    assert_eq!(given.order, ffi::AVChannelOrder::AV_CHANNEL_ORDER_NATIVE);
    // SAFETY: a layout in native order is a mask.
    assert_eq!(unsafe { given.u.mask }, ffi::AV_CH_LAYOUT_STEREO);
}

#[test]
fn parameters_with_no_layout_have_the_usual_one() {
    let of = |name| {
        let mut parameters = ffmpeg_next::codec::Parameters::new();
        let frame = frame_of(name);
        // SAFETY: both are valid, and the parameters' layout theirs to set.
        unsafe {
            let layout = &mut (*parameters.as_mut_ptr()).ch_layout;
            assert_eq!(
                ffi::av_channel_layout_copy(layout, &(*frame.as_ptr()).ch_layout),
                0
            );
        }
        format!("{:?}", Layout::of_parameters(&parameters))
    };
    assert_eq!(of("5.1(side)"), "5.1(side)");
    assert_eq!(of("2C"), "stereo");
    assert_eq!(of("6C"), "5.1");
}

#[test]
fn a_layout_says_where_its_center_is() {
    let center = |name| Layout::of(&mut frame_of(name)).center();
    assert_eq!(center("5.1"), Some(2));
    assert_eq!(center("7.1"), Some(2));
    assert_eq!(center("3.0"), Some(2));
    assert_eq!(center("FC+FL+FR"), Some(0));
    assert_eq!(center("stereo"), None);
    assert_eq!(center("quad"), None);
    assert_eq!(center("ambisonic 1"), None);
    // All there is is no center of anything.
    assert_eq!(center("mono"), None);
}
