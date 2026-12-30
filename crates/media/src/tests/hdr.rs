use ffmpeg::util::color::TransferCharacteristic;
use ffmpeg::util::format::Pixel;

use super::*;

#[test]
fn runs_over_rows_with_padding() {
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let (width, height, stride) = (3, 200, 3 * 6 + 10);
    let mut data = vec![0u8; stride * height];
    // The last pixel of the last row is PQ reference white.
    let white = ((0.5806f32 * 65535.0).round() as u16).to_le_bytes();
    let last = (height - 1) * stride + (width - 1) * 6;
    for i in 0..3 {
        data[last + 2 * i..][..2].copy_from_slice(&white);
    }
    let out = tone_mapped(&mut mapper, &data, stride, width, height);
    assert_eq!(out.len(), width * height * 4);
    assert_eq!(&out[..4], &[0, 0, 0, 255]);
    assert!(out[out.len() - 4] > 230);
}

/// A shot whose trim for 100 nits keeps all of its tone detail.
fn detailed_shot() -> ShotCurve {
    let trim = ::hdr::Trim {
        tone_detail: 4095,
        ..::hdr::Trim::new(2081, [2048; 5])
    };
    ShotCurve::new([0, 1229, 3079], [2048; 3], 3079, &[trim])
}

/// A shot's tone detail is worked out on the whole picture first, its
/// rows' padding left out, as the hdr crate works it out: fine stripes
/// come out further apart than without it.
#[test]
fn works_out_a_shots_tone_detail_first() {
    let (width, height, stride) = (24, 6, 24 * 6 + 10);
    let mut data = vec![0xff; stride * height];
    let code = |x: usize| {
        let signal = if x.is_multiple_of(2) { 0.60f32 } else { 0.66 };
        ((signal * 65535.0).round() as u16).to_le_bytes()
    };
    for row in data.chunks_mut(stride) {
        for (x, pixel) in row[..width * 6]
            .as_chunks_mut::<6>()
            .0
            .iter_mut()
            .enumerate()
        {
            *pixel = [code(x); 3].concat().try_into().unwrap();
        }
    }
    let shot = detailed_shot();
    let mapper = || {
        let mut mapper = ToneMapper::new(Transfer::Pq);
        mapper.set_shot_curve(Some(&shot));
        mapper
    };
    let out = tone_mapped(&mut mapper(), &data, stride, width, height);

    let row = |y: usize| &data[y * stride..][..width * 6];
    let rows = |mapper: &ToneMapper| -> Vec<u8> {
        let mut out = vec![0; width * height * 4];
        for (y, bgra) in out.chunks_mut(width * 4).enumerate() {
            mapper.row(y, row(y), bgra);
        }
        out
    };
    let without = rows(&mapper());
    let mut readied = mapper();
    readied.ready_detail(width, height, row);
    assert_eq!(out, rows(&readied));
    let green = |out: &[u8], x: usize| i32::from(out[4 * (2 * width + x) + 1]);
    let apart = |out: &[u8]| green(out, 13) - green(out, 12);
    assert!(
        apart(&out) > apart(&without),
        "{} {}",
        apart(&out),
        apart(&without)
    );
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

/// The tone mapping of a block not following its video's own curves.
const NOT_FOLLOWING: ToneMapping = ToneMapping {
    own: false,
    curve: ToneCurve::Reinhard,
};

#[test]
fn a_scene_curve_attached_is_found_again_while_its_followed() {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    let curve = sample_curve();
    attach_scene_curve(&mut frame, &curve).unwrap();
    let found = scene_curve(&frame, ToneMapping::default());
    assert_eq!(found.map(|found| found.count), Some(curve.count));
    assert_eq!(scene_curve(&frame, NOT_FOLLOWING), None, "off");
    assert_eq!(offered(&frame), Offered::Hdr10Plus);
}

/// A curve as `ignore/Mystery Box Dolby Vision Profile 5.mp4`'s RPU gives
/// it for its first shot: mastered at 1,000 nits, trimmed for 100.
fn sample_shot() -> ShotCurve {
    let trim = ::hdr::Trim::new(2081, [2310, 2048, 2363, 993, 2089]);
    ShotCurve::new([12, 1716, 3026], [2048; 3], 3079, &[trim])
}

#[test]
fn a_shot_curve_attached_is_found_again_while_its_followed() {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert_eq!(offered(&frame), Offered::Hdr);
    let curve = sample_shot();
    attach_shot_curve(&mut frame, &curve).unwrap();
    assert_eq!(shot_curve(&frame, ToneMapping::default()), Some(curve));
    assert_eq!(shot_curve(&frame, NOT_FOLLOWING), None, "off");
    assert_eq!(offered(&frame), Offered::DolbyVision);
}

/// Dolby Vision reshaped by its own metadata is HDR whatever its frame is
/// tagged, without an HDR10+ curve, which it isn't shown by.
#[test]
fn reshaped_dolby_vision_offers_no_scene_curve() {
    let mut frame = crate::dovi::tests::rpu_frame((16, 16), [512; 3], 3696);
    assert!(dovi::reshaping(&frame).is_some());
    assert_eq!(offered(&frame), Offered::Hdr);
    attach_scene_curve(&mut frame, &sample_curve()).unwrap();
    assert_eq!(offered(&frame), Offered::Hdr);
}

#[test]
fn sdr_offers_nothing_to_tone_map() {
    let frame = frame::Video::new(Pixel::YUV420P, 2, 2);
    assert_eq!(offered(&frame), Offered::Sdr);
}
