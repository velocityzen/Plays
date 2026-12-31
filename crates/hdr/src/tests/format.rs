use ffmpeg_next::util::color::{Primaries, Range, Space, TransferCharacteristic as Curve};
use ffmpeg_next::util::format::Pixel;

use super::*;
use crate::testing::{attach_hdr10, attach_hdr10_plus, attach_rpu, profile5};

/// What a file with no label says, but for its range.
const UNLABELED: Colors = Colors {
    range: Range::MPEG,
    space: Space::Unspecified,
    primaries: Primaries::Unspecified,
    transfer: Curve::Unspecified,
};

/// The label of an HDR10 file.
const HDR10: Colors = Colors {
    range: Range::MPEG,
    space: Space::BT2020NCL,
    primaries: Primaries::BT2020,
    transfer: Curve::SMPTE2084,
};

/// The label of an HD SDR file.
const HD: Colors = Colors {
    range: Range::MPEG,
    space: Space::BT709,
    primaries: Primaries::BT709,
    transfer: Curve::BT709,
};

#[test]
fn steps_go_through_what_the_label_says_and_each_format_and_round() {
    let every = std::iter::once(None).chain(ColorFormat::ALL.map(Some));
    let every = Vec::from_iter(every);
    for (at, &format) in every.iter().enumerate() {
        assert_eq!(ColorFormat::place(format), at);
        let next = every[(at + 1) % every.len()];
        assert_eq!(ColorFormat::step(format, false), next);
        assert_eq!(ColorFormat::step(next, true), format);
    }
}

#[test]
fn a_format_is_found_by_its_key_alone() {
    for format in ColorFormat::ALL {
        assert_eq!(ColorFormat::from_key(format.key()), Some(format));
    }
    for wrong in ["", "HDR10", "hdr", "hdr-p3 ", "auto", "dolby-vision"] {
        assert_eq!(ColorFormat::from_key(wrong), None, "{wrong:?}");
    }
}

#[test]
fn a_file_with_no_label_gets_the_usual_colors_of_the_format() {
    let of = |format: ColorFormat, height| {
        let colors = format.colors(UNLABELED, height);
        assert_eq!(colors.range, Range::MPEG);
        (colors.primaries, colors.transfer, colors.space)
    };
    let wide = Primaries::BT2020;
    for (height, by_height) in [(2160, Space::BT709), (576, Space::SMPTE170M)] {
        assert_eq!(
            of(ColorFormat::Sdr, height),
            (Primaries::BT709, Curve::BT709, by_height)
        );
        assert_eq!(
            of(ColorFormat::HdrP3, height),
            (Primaries::SMPTE432, Curve::SMPTE2084, by_height)
        );
        assert_eq!(
            of(ColorFormat::Hdr10, height),
            (wide, Curve::SMPTE2084, Space::BT2020NCL)
        );
        assert_eq!(
            of(ColorFormat::Hlg, height),
            (wide, Curve::ARIB_STD_B67, Space::BT2020NCL)
        );
    }
}

/// A label that is wrong about one property can be correct about another: its
/// range always stays, and its matrix does if it fits the format.
#[test]
fn a_matrix_that_the_label_can_be_right_about_stays() {
    let space = |format: ColorFormat, label| format.colors(label, 2160).space;
    // Its curve and primaries alone are wrong.
    assert_eq!(space(ColorFormat::HdrP3, HDR10), Space::BT2020NCL);
    assert_eq!(space(ColorFormat::HdrP3, HD), Space::BT709);
    let pq_in_709 = Colors {
        space: Space::BT709,
        ..HDR10
    };
    assert_eq!(space(ColorFormat::Hdr10, pq_in_709), Space::BT709);
    assert_eq!(space(ColorFormat::Hlg, HDR10), Space::BT2020NCL);
    // SDR's matrix is no HDR10's, nor the other way round.
    assert_eq!(space(ColorFormat::Hdr10, HD), Space::BT2020NCL);
    assert_eq!(space(ColorFormat::Sdr, HDR10), Space::BT709);
    // SDR can be in BT.2020 too, and says so.
    let wide_sdr = Colors {
        transfer: Curve::BT2020_10,
        ..HDR10
    };
    assert_eq!(space(ColorFormat::Sdr, wide_sdr), Space::BT2020NCL);
    // Dolby Vision's IPT is none that a picture can be shown by.
    let ipt = Colors {
        space: Space::IPT_C2,
        ..HDR10
    };
    assert_eq!(space(ColorFormat::HdrP3, ipt), Space::BT709);
    assert_eq!(space(ColorFormat::Hdr10, ipt), Space::BT2020NCL);
    let full = Colors {
        range: Range::JPEG,
        ..HD
    };
    for format in ColorFormat::ALL {
        assert_eq!(format.colors(full, 2160).range, Range::JPEG);
    }
}

/// A frame labeled HDR10, with the metadata of HDR10, HDR10+ and Dolby Vision.
fn with_all_metadata() -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 16, 16);
    HDR10.label(&mut frame);
    attach_hdr10(&mut frame, Some(1000), Some((4000, 1, true)));
    attach_hdr10_plus(&mut frame, [100_000; 3]);
    let (header, mapping, color) = profile5();
    attach_rpu(&mut frame, &header, &mapping, &color, None);
    frame
}

/// Whether `frame` has metadata of HDR10, of HDR10+ and of Dolby Vision.
fn metadata(frame: &frame::Video) -> [bool; 3] {
    [
        ffmpeg_safe::frame::<sys::MasteringDisplay>(frame).is_some()
            && ffmpeg_safe::frame::<sys::ContentLightLevel>(frame).is_some(),
        ffmpeg_safe::frame::<sys::DynamicHdrPlus>(frame).is_some(),
        ffmpeg_safe::rpu(frame).is_some(),
    ]
}

#[test]
fn a_frame_loses_the_metadata_that_is_not_of_the_format_and_keeps_its_samples() {
    for (format, kept) in [
        (ColorFormat::Sdr, [false; 3]),
        (ColorFormat::Hlg, [false; 3]),
        (ColorFormat::Hdr10, [true, true, false]),
        (ColorFormat::HdrP3, [true, true, false]),
    ] {
        let mut frame = with_all_metadata();
        ffmpeg_safe::plane_mut(&mut frame, 0).unwrap().0.fill(42);
        assert_eq!(metadata(&frame), [true; 3]);
        // Twice is as once.
        for _ in 0..2 {
            format.relabel(&mut frame);
            assert_eq!(metadata(&frame), kept, "{format:?}");
            let colors = Colors::of_frame(&frame);
            assert_eq!(colors, format.colors(colors, 16));
            assert_eq!(crate::Transfer::of(&frame), format.transfer());
            let (samples, _) = ffmpeg_safe::plane(&frame, 0).unwrap();
            assert!(samples.iter().all(|byte| *byte == 42));
        }
    }
}

#[test]
fn a_frame_in_rgb_gets_no_matrix() {
    for format in ColorFormat::ALL {
        let mut frame = frame::Video::new(Pixel::GBRP10LE, 16, 16);
        UNLABELED.label(&mut frame);
        format.relabel(&mut frame);
        let colors = Colors::of_frame(&frame);
        assert_eq!(colors.space, Space::RGB, "{format:?}");
        assert_eq!(crate::Transfer::of(&frame), format.transfer());
    }
}
