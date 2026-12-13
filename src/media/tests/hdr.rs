use ffmpeg::util::color::TransferCharacteristic;
use ffmpeg::util::format::Pixel;

use super::*;

#[test]
fn a_peak_attached_is_found_again() {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert_eq!(peak_nits(&frame), None);
    attach_peak(&mut frame, 812.4).unwrap();
    assert_eq!(peak_nits(&frame), Some(812.0));
}

#[test]
fn runs_over_rows_with_padding() {
    let mapper = ToneMapper::new(Transfer::Pq);
    let (width, height, stride) = (3, 200, 3 * 6 + 10);
    let mut data = vec![0u8; stride * height];
    // The last pixel of the last row is PQ reference white.
    let white = ((0.5806f32 * 65535.0).round() as u16).to_le_bytes();
    let last = (height - 1) * stride + (width - 1) * 6;
    for i in 0..3 {
        data[last + 2 * i..][..2].copy_from_slice(&white);
    }
    let out = tone_mapped(&mapper, &data, stride, width, height);
    assert_eq!(out.len(), width * height * 4);
    assert_eq!(&out[..4], &[0, 0, 0, 255]);
    assert!(out[out.len() - 4] > 230);
}

#[test]
fn tone_mapping_keeps_alpha() {
    let mapper = ToneMapper::new(Transfer::Pq);
    let (width, height, stride) = (2, 70, 2 * 8 + 6);
    let mut data = vec![0u8; stride * height];
    // Each row's first pixel PQ reference white and clear, its second
    // black and half opaque.
    let white = ((0.5806f32 * 65535.0).round() as u16).to_le_bytes();
    for y in 0..height {
        let row = &mut data[y * stride..];
        for i in 0..3 {
            row[2 * i..][..2].copy_from_slice(&white);
        }
        row[14..16].copy_from_slice(&32768u16.to_le_bytes());
    }
    let out = tone_mapped_with_alpha(&mapper, &data, stride, width, height);
    assert_eq!(out.len(), width * height * 4);
    for pixel in out.as_chunks::<8>().0 {
        assert!(pixel[..3].iter().all(|&c| c > 230), "{pixel:?}");
        assert_eq!(pixel[3], 0);
        assert_eq!(pixel[4..], [0, 0, 0, 128]);
    }
}

/// A curve as `ignore/DVprofile10.mkv`'s HDR10+ gives it: made for 500
/// nits, for a scene of 5,638.
fn sample_curve() -> SceneCurve {
    let anchors = [172, 372, 552, 727, 815, 842, 872, 906, 935].map(|a| a as f32 / 1023.0);
    SceneCurve::new(500.0, 5638.2, [40.0 / 4095.0, 76.0 / 4095.0], &anchors).unwrap()
}

/// As a block not following Auto, the file's dynamic curves, converts pictures.
fn not_following<T>(convert: impl FnOnce() -> T) -> T {
    let tone = ToneMapping {
        own: false,
        curve: ToneCurve::Reinhard,
    };
    picture::looking(
        picture::Look {
            gamma: [1.0; 2],
            tone,
        },
        convert,
    )
}

#[test]
fn a_scene_curve_attached_is_found_again_while_its_followed() {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    let curve = sample_curve();
    attach_scene_curve(&mut frame, &curve).unwrap();
    let found = scene_curve(&frame);
    assert_eq!(found.map(|found| found.count), Some(curve.count));
    assert_eq!(not_following(|| scene_curve(&frame)), None, "off");
    assert_eq!(offered(&frame, false), picture::Offered::Hdr10Plus);
}

#[test]
fn gpui_takes_a_curve_back_from_its_bytes() {
    let curve = gpui_curve(&sample_curve());
    assert_eq!(gpui::SceneCurve::from_bytes(&curve.to_bytes()), Some(curve));
    assert_eq!(gpui::SceneCurve::from_bytes(&curve.to_bytes()[4..]), None);
    let none = gpui::SceneCurve {
        anchor_count: 0,
        ..curve
    };
    assert_eq!(gpui::SceneCurve::from_bytes(&none.to_bytes()), None);
}

#[test]
fn gpui_leaves_a_scene_that_fits_to_its_own_tone_mapping() {
    let curve = sample_curve();
    let params = gpui_curve(&curve).shader_params(curve.peak);
    assert_eq!(params, [0.0; gpui::SCENE_CURVE_FLOATS]);
}

/// A curve as `ignore/Mystery Box Dolby Vision Profile 5.mp4`'s RPU gives
/// it for its first shot: mastered at 1,000 nits, trimmed for 100.
fn sample_shot() -> ShotCurve {
    let trim = ::hdr::Trim {
        target: 2081,
        codes: [2310, 2048, 2363, 993, 2089],
    };
    ShotCurve::new([12, 1716, 3026], [2048; 3], 3079, &[trim])
}

#[test]
fn a_shot_curve_attached_is_found_again_while_its_followed() {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert_eq!(offered(&frame, false), picture::Offered::Hdr);
    assert_eq!(offered(&frame, true), picture::Offered::Hdr);
    let curve = sample_shot();
    attach_shot_curve(&mut frame, &curve).unwrap();
    assert_eq!(shot_curve(&frame), Some(curve));
    assert_eq!(not_following(|| shot_curve(&frame)), None, "off");
    assert_eq!(offered(&frame, false), picture::Offered::DolbyVision);
}

#[test]
fn sdr_offers_nothing_to_tone_map() {
    let frame = frame::Video::new(Pixel::YUV420P, 2, 2);
    assert_eq!(offered(&frame, false), picture::Offered::Sdr);
}

#[test]
fn gpui_numbers_each_of_plays_curves_apart() {
    let numbers: Vec<u8> = ToneCurve::ALL
        .map(|curve| gpui_tone_curve(curve).number())
        .to_vec();
    for (curve, &number) in ToneCurve::ALL.iter().zip(&numbers) {
        assert!(number > 0, "a pixel buffer's number is above 0");
        assert_eq!(
            gpui::ToneCurve::from_number(number),
            Some(gpui_tone_curve(*curve))
        );
    }
    let mut apart = numbers.clone();
    apart.dedup();
    assert_eq!(apart, numbers);
    assert_eq!(
        gpui_tone_curve(ToneCurve::default()),
        gpui::ToneCurve::default()
    );
}

#[test]
fn gpui_takes_a_shot_curve_back_from_its_bytes() {
    let curve = gpui_shot_curve(&sample_shot());
    let bytes = curve.to_bytes();
    assert_eq!(gpui::ShotCurve::from_bytes(&bytes), Some(curve));
    assert_eq!(gpui::ShotCurve::from_bytes(&bytes[4..]), None);
    let too_many = gpui::ShotCurve {
        trim_count: gpui::SHOT_CURVE_TRIMS + 1,
        ..curve
    };
    assert_eq!(gpui::ShotCurve::from_bytes(&too_many.to_bytes()), None);
    let mut not_a_number = bytes;
    not_a_number[..4].copy_from_slice(&f32::NAN.to_ne_bytes());
    assert_eq!(gpui::ShotCurve::from_bytes(&not_a_number), None);
}
