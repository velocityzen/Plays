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
