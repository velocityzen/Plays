use super::*;

#[test]
fn asks_videotoolbox_only_of_av1() {
    let videotoolbox = Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
    assert!(decodes(codec::Id::HEVC, videotoolbox));
    assert!(decodes(codec::Id::AV1, Kind::AV_HWDEVICE_TYPE_VAAPI));
    // What it says of AV1 is checked against trying it, in
    // `av1_decodes_on_the_gpu_where_it_can`.
}
