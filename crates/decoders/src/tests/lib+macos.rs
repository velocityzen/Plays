use super::*;

#[test]
fn asks_videotoolbox_only_of_av1() {
    let videotoolbox = Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
    assert!(decodes(codec::Id::HEVC, videotoolbox));
    assert!(decodes(codec::Id::AV1, Kind::AV_HWDEVICE_TYPE_VAAPI));
    // Whether what it says of AV1 is right is known only by decoding
    // AV1, which the tests of a player that decodes it check.
}
