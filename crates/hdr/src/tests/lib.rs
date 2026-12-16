use ffmpeg_next::util::color::{Space, TransferCharacteristic as Trc};
use ffmpeg_next::util::format::Pixel;

use super::*;

#[test]
fn reads_hdr_by_its_transfer_in_any_matrix() {
    let of = |transfer, space| {
        let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
        frame.set_color_transfer_characteristic(transfer);
        frame.set_color_space(space);
        Transfer::of(&frame)
    };
    assert_eq!(of(Trc::SMPTE2084, Space::BT2020NCL), Some(Transfer::Pq));
    assert_eq!(of(Trc::ARIB_STD_B67, Space::BT2020NCL), Some(Transfer::Hlg));
    assert_eq!(of(Trc::SMPTE2084, Space::Unspecified), Some(Transfer::Pq));
    assert_eq!(of(Trc::SMPTE2084, Space::IPT_C2), Some(Transfer::Pq));
    assert_eq!(of(Trc::ARIB_STD_B67, Space::SMPTE170M), Some(Transfer::Hlg));
    assert_eq!(of(Trc::BT709, Space::BT2020NCL), None);
    assert_eq!(of(Trc::BT2020_10, Space::BT2020NCL), None);
    assert_eq!(of(Trc::Unspecified, Space::Unspecified), None);
}
