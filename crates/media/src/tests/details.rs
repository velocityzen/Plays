use std::path::Path;

use ffmpeg_next::{codec, media};

use super::*;
use crate::probe::tests::interlaced;
use crate::testing::fixture;

/// What the console is told of the video in `name`, in `tests/fixtures`.
fn of(name: &str) -> VideoDetails {
    of_file(&fixture(name))
}

fn of_file(path: &Path) -> VideoDetails {
    ffmpeg::init().unwrap();
    let input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(media::Type::Video).unwrap();
    let context = codec::Context::from_parameters(stream.parameters()).unwrap();
    VideoDetails::of(&context.decoder().video().unwrap())
}

#[test]
fn a_video_says_if_its_dolby_vision() {
    let profile_20 = of("clip-dv-ipt.mp4");
    let configuration = profile_20.dolby_vision.as_ref();
    assert_eq!(configuration.map(|dolby| dolby.profile), Some(20));
    assert_eq!(profile_20.enhancement, None);
    assert_eq!(profile_20.transfer, Some("smpte2084"));
    assert!(of("clip-hdr10.mkv").dolby_vision.is_none());
    assert!(of("clip.mp4").dolby_vision.is_none());
}

#[test]
fn a_video_says_if_its_pictures_are_interlaced() {
    assert!(of_file(&interlaced()).interlaced);
    assert!(!of("clip.mp4").interlaced);
}

#[test]
fn hdr_is_pq_hlg_or_dolby_vision_whatever_its_transfer() {
    let dolby_vision = DolbyVision {
        name: "5".into(),
        profile: 5,
        level: 6,
        compatibility: 0,
        base_layer: true,
        enhancement_layer: false,
    };
    let with = |transfer, is_dolby_vision: bool| VideoDetails {
        transfer,
        dolby_vision: is_dolby_vision.then(|| dolby_vision.clone()),
        ..VideoDetails::default()
    };
    assert!(with(Some("smpte2084"), false).hdr());
    assert!(with(Some("arib-std-b67"), false).hdr());
    assert!(with(None, true).hdr(), "profile 5's says nothing");
    assert!(with(Some("bt709"), true).hdr(), "profile 8.2's SDR base");
    assert!(!with(Some("bt709"), false).hdr());
    assert!(!with(None, false).hdr());
    let enhanced = VideoDetails {
        enhancement: Some(Enhancement::Minimal),
        ..VideoDetails::default()
    };
    assert!(enhanced.hdr(), "its layer in a track of its own");
}

#[test]
fn prores_raw_developed_is_hdr_and_bt2020s_ycbcr_in_video_range() {
    use crate::raw::Developed;
    use subtitles::{Matrix, YCbCr};
    // As its stream says it: a mosaic, linear.
    let mut raw = VideoDetails {
        transfer: Some("linear"),
        ..VideoDetails::default()
    };
    assert!(!raw.hdr());
    raw.develop_into(Developed {
        width: 4096,
        height: 2160,
        pixel_format: "yuv420p10le",
        bit_depth: 10,
        matrix: "bt2020nc",
        primaries: "bt2020",
        transfer: "smpte2084",
        range: "limited",
        hdr: "HDR10",
        max_cll: 2384,
    });
    assert!(raw.hdr());
    assert_eq!(
        raw.ycbcr,
        Some(YCbCr {
            matrix: Matrix::Bt2020,
            full_range: false
        })
    );
    assert_eq!(raw.developed.map(|developed| developed.max_cll), Some(2384));
}

#[test]
fn pictures_are_encoded_as_they_say_or_as_their_height_suggests() {
    use subtitles::{Matrix, YCbCr};
    let colors = |space, range| Colors {
        range,
        space,
        primaries: color::Primaries::Unspecified,
        transfer: color::TransferCharacteristic::Unspecified,
    };
    let encoded = |format, space, range, height| ycbcr(format, colors(space, range), height);
    let tv = |matrix| {
        Some(YCbCr {
            matrix,
            full_range: false,
        })
    };
    let (yuv, unsaid, mpeg) = (
        Pixel::YUV420P,
        color::Space::Unspecified,
        color::Range::MPEG,
    );
    assert_eq!(
        encoded(yuv, color::Space::BT709, mpeg, 480),
        tv(Matrix::Bt709)
    );
    assert_eq!(encoded(yuv, unsaid, mpeg, 720), tv(Matrix::Bt709));
    assert_eq!(encoded(yuv, unsaid, mpeg, 719), tv(Matrix::Bt601));
    assert_eq!(
        encoded(yuv, color::Space::BT470BG, mpeg, 1080),
        tv(Matrix::Bt601)
    );
    assert_eq!(encoded(yuv, color::Space::FCC, mpeg, 1080), tv(Matrix::Fcc));
    assert_eq!(
        encoded(yuv, color::Space::SMPTE240M, mpeg, 1080),
        tv(Matrix::Smpte240M)
    );
    assert_eq!(
        encoded(yuv, color::Space::BT2020NCL, mpeg, 1080),
        tv(Matrix::Bt2020)
    );
    assert_eq!(
        encoded(yuv, color::Space::BT2020CL, mpeg, 1080),
        tv(Matrix::Bt2020)
    );
    // The full range where it says, or for JPEG's format.
    let full = encoded(yuv, color::Space::BT709, color::Range::JPEG, 1080);
    assert_eq!(full.map(|ycbcr| ycbcr.full_range), Some(true));
    let jpeg = encoded(Pixel::YUVJ420P, unsaid, color::Range::Unspecified, 480);
    assert_eq!(jpeg.map(|ycbcr| ycbcr.full_range), Some(true));
    // None for R'G'B'.
    assert_eq!(encoded(Pixel::RGB24, color::Space::BT709, mpeg, 1080), None);
    assert_eq!(encoded(Pixel::GBRP, unsaid, mpeg, 1080), None);
    assert_eq!(encoded(yuv, color::Space::RGB, mpeg, 1080), None);
    assert!(of("clip.mp4").ycbcr.is_some());
}
