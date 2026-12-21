use std::ffi::c_int;

use super::*;

/// The side data of `kind` in `sides`, an array of `count` of FFmpeg's.
///
/// # Safety
///
/// `sides` must hold `count` valid side data.
unsafe fn found<T: Copy>(
    sides: *const *mut ffi::AVFrameSideData,
    count: c_int,
    kind: ffi::AVFrameSideDataType,
) -> Vec<T> {
    let count = usize::try_from(count).unwrap();
    // SAFETY: as the caller says; each of its kind is as big as a `T`.
    unsafe {
        (0..count)
            .map(|index| *sides.add(index))
            .filter(|&side| (*side).type_ == kind)
            .map(|side| {
                assert_eq!((*side).size, size_of::<T>());
                (*side).data.cast::<T>().read_unaligned()
            })
            .collect()
    }
}

const DISPLAY: ffi::AVFrameSideDataType =
    ffi::AVFrameSideDataType::AV_FRAME_DATA_MASTERING_DISPLAY_METADATA;
const LIGHT: ffi::AVFrameSideDataType = ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL;

#[test]
fn an_encoder_opens_with_hdr10s_values_all_unknown() {
    let mut context = ffmpeg::codec::context::Context::new()
        .encoder()
        .video()
        .expect("a video encoder's context");
    assert!(unknown_hdr10(&mut context));
    // Again, in place of the first.
    assert!(unknown_hdr10(&mut context));
    // SAFETY: the context and its side data are valid while borrowed.
    let (displays, lights) = unsafe {
        let raw = context.as_ptr();
        let sides = (*raw).decoded_side_data.cast_const();
        let count = (*raw).nb_decoded_side_data;
        (
            found::<ffmpeg_safe::sys::MasteringDisplay>(sides, count, DISPLAY),
            found::<ffmpeg_safe::sys::ContentLightLevel>(sides, count, LIGHT),
        )
    };
    let zero = ffi::AVRational { num: 0, den: 1 };
    assert_eq!(displays.len(), 1);
    let display = displays[0];
    // Whole numbers, each over 1: NVENC divides by each.
    assert_eq!(display.display_primaries, [[zero; 2]; 3]);
    assert_eq!(display.white_point, [zero; 2]);
    assert_eq!([display.min_luminance, display.max_luminance], [zero; 2]);
    assert_eq!((display.has_primaries, display.has_luminance), (0, 0));
    let lights: Vec<_> = lights.iter().map(|l| (l.max_cll, l.max_fall)).collect();
    assert_eq!(lights, [(0, 0)]);
}

#[test]
fn a_frames_hdr10_values_go_with_it_to_the_gpu() {
    let mut said = frame::Video::new(Pixel::P010LE, 2, 2);
    let light = ffmpeg_safe::sys::ContentLightLevel {
        max_cll: 1500,
        max_fall: 400,
    };
    assert!(ffmpeg_safe::put_frame(&mut said, light));
    let mut uploaded = frame::Video::new(Pixel::P010LE, 2, 2);
    // SAFETY: two frames, each valid while borrowed.
    assert!(unsafe { copy_hdr10(said.as_ptr(), uploaded.as_mut_ptr()) });
    assert_eq!(
        ffmpeg_safe::frame::<ffmpeg_safe::sys::ContentLightLevel>(&uploaded),
        Some(&light)
    );
    assert!(ffmpeg_safe::frame::<ffmpeg_safe::sys::MasteringDisplay>(&uploaded).is_none());

    // A frame that says none gives none.
    let bare = frame::Video::new(Pixel::P010LE, 2, 2);
    let mut uploaded = frame::Video::new(Pixel::P010LE, 2, 2);
    // SAFETY: as above.
    assert!(unsafe { copy_hdr10(bare.as_ptr(), uploaded.as_mut_ptr()) });
    // SAFETY: the frame is valid while borrowed.
    assert_eq!(unsafe { (*uploaded.as_ptr()).nb_side_data }, 0);
}

/// NVENC encoding in PQ, HDR10 or Dolby Vision reshaped into it, opens
/// with HDR10's values all unknown, so that it writes its frames'. In HLG
/// or SDR it doesn't, and VA-API, which writes a frame's own, never does.
#[test]
fn nvenc_in_pq_opens_with_hdr10s_values() {
    use crate::encode::Colors;

    let opens = |encoder, colors, reshapes| {
        opens_with_hdr10(&VideoSettings {
            encoder,
            codec: VideoCodec::Hevc,
            width: 64,
            height: 32,
            ten_bit: true,
            bit_rate: 1_000_000,
            time_base: ffmpeg::Rational::new(1, 25),
            frame_rate: None,
            colors,
            reshapes,
            global_header: false,
        })
    };
    let hlg = Colors {
        transfer: Some(ffi::AVColorTransferCharacteristic::AVCOL_TRC_ARIB_STD_B67),
        ..Colors::HDR10
    };
    assert!(opens("hevc_nvenc", Some(Colors::HDR10), false));
    assert!(opens("hevc_nvenc", Some(Colors::HDR10), true));
    assert!(!opens("hevc_nvenc", Some(hlg), false));
    assert!(!opens("hevc_nvenc", Some(Colors::default()), false));
    assert!(!opens("hevc_nvenc", None, true));
    assert!(!opens("hevc_vaapi", Some(Colors::HDR10), false));
}
