use super::*;

#[test]
fn asks_videotoolbox_only_of_av1() {
    let videotoolbox = Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
    assert!(decodes(codec::Id::HEVC, videotoolbox));
    assert!(decodes(codec::Id::AV1, Kind::AV_HWDEVICE_TYPE_VAAPI));
    // Whether what it says of AV1 is right is known only by decoding
    // AV1, which the tests of a player that decodes it check.
}

/// Each kind of ProRes is asked of by its own FourCC, ProRes by none, and
/// the other codecs by theirs, of no kind.
#[test]
fn videotoolbox_is_asked_of_each_kind_of_prores_by_its_fourcc() {
    for kind in ProRes::ALL {
        assert_eq!(
            os::asked_of(kind.id(), Some(kind.fourcc())),
            Some(kind.fourcc())
        );
    }
    assert_eq!(os::asked_of(codec::Id::PRORES, None), None);
    assert_eq!(os::asked_of(codec::Id::H264, None), Some(*b"avc1"));
    assert_eq!(os::asked_of(codec::Id::H264, Some(*b"apcn")), None);
    assert_eq!(os::asked_of(codec::Id::MPEG4, None), None);
}
