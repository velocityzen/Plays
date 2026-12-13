use super::*;
use crate::media::decoder::base_layer::tests::{sized, start_coded, unit};

/// An H.264 NAL unit of `kind`, referred to, holding `body`.
pub(super) fn avc(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut unit = vec![0x60 | kind];
    unit.extend(body);
    unit
}

/// H.264's SEI, SPS, PPS and access unit delimiter.
const AVC_HEADERS: [u8; 4] = [9, 6, 7, 8];
/// HEVC's VPS, SPS, PPS, access unit delimiter and SEI.
const HEVC_HEADERS: [u8; 5] = [35, 32, 33, 34, 39];

/// `units` framed each way a stream may frame them.
fn framings(units: &[Vec<u8>]) -> Vec<(Framing, Vec<u8>)> {
    let mut framed: Vec<_> = [1, 2, 4]
        .map(|bytes| (Framing::Sized(bytes), sized(units, bytes)))
        .into();
    framed.push((Framing::StartCodes, start_coded(units)));
    framed
}

fn keyframes(codec: Codec, framing: Framing) -> Keyframes {
    Keyframes { codec, framing }
}

#[test]
fn an_h264_idr_starts_afresh_and_no_other_picture_does() {
    for kind in 1..=5 {
        let mut units: Vec<_> = AVC_HEADERS.iter().map(|&h| avc(h, &[1, 2])).collect();
        units.push(avc(kind, &[3, 4, 5]));
        units.push(avc(kind, &[6]));
        for (framing, packet) in framings(&units) {
            assert_eq!(
                keyframes(Codec::H264, framing).starts_afresh(&packet),
                kind == IDR,
                "a slice of kind {kind}, {framing:?}"
            );
        }
    }
}

#[test]
fn an_hevc_idr_bla_or_cra_starts_afresh_and_no_other_picture_does() {
    for kind in 0..=31 {
        let mut units: Vec<_> = HEVC_HEADERS.iter().map(|&h| unit(h, 0, &[1, 2])).collect();
        units.push(unit(kind, 0, &[3, 4, 5]));
        for (framing, packet) in framings(&units) {
            assert_eq!(
                keyframes(Codec::Hevc, framing).starts_afresh(&packet),
                (16..=21).contains(&kind),
                "a slice of kind {kind}, {framing:?}"
            );
        }
    }
}

#[test]
fn an_h264_idr_closes_off_the_pictures_before_it_and_no_other_picture_does() {
    for kind in 1..=5 {
        let mut units: Vec<_> = AVC_HEADERS.iter().map(|&h| avc(h, &[1, 2])).collect();
        units.push(avc(kind, &[3, 4, 5]));
        for (framing, packet) in framings(&units) {
            assert_eq!(
                keyframes(Codec::H264, framing).closes(&packet),
                kind == IDR,
                "a slice of kind {kind}, {framing:?}"
            );
        }
    }
}

#[test]
fn an_hevc_idr_or_bla_closes_off_the_pictures_before_it_and_a_cra_or_others_dont() {
    // A CRA's leading pictures may refer to those before it.
    const CRA: u8 = 21;
    for kind in 0..=31 {
        let mut units: Vec<_> = HEVC_HEADERS.iter().map(|&h| unit(h, 0, &[1, 2])).collect();
        units.push(unit(kind, 0, &[3, 4, 5]));
        for (framing, packet) in framings(&units) {
            assert_eq!(
                keyframes(Codec::Hevc, framing).closes(&packet),
                (16..CRA).contains(&kind),
                "a slice of kind {kind}, {framing:?}"
            );
        }
    }
}

#[test]
fn a_packet_with_no_slice_or_that_cant_be_read_closes_nothing_off() {
    let h264 = keyframes(Codec::H264, Framing::Sized(4));
    let hevc = keyframes(Codec::Hevc, Framing::Sized(4));
    assert!(!h264.closes(&[]));
    assert!(!hevc.closes(&[]));
    let headers: Vec<_> = AVC_HEADERS.iter().map(|&h| avc(h, &[1])).collect();
    assert!(!h264.closes(&sized(&headers, 4)), "no slice");
    let mut cut = sized(&[avc(IDR, &[1, 2, 3])], 4);
    cut.pop();
    assert!(!h264.closes(&cut));
    let mut cut = sized(&[unit(20, 0, &[1, 2, 3])], 4);
    cut.pop();
    assert!(!hevc.closes(&cut));
    // Of two layers, the base layer's picture tells.
    assert!(!hevc.closes(&sized(&[unit(20, 1, &[1]), unit(1, 0, &[2])], 4)));
    assert!(hevc.closes(&sized(&[unit(1, 1, &[1]), unit(20, 0, &[2])], 4)));
}

/// Of HEVC of two layers, the base layer's picture tells, as the decoder
/// on the GPU is given that alone.
#[test]
fn of_two_layers_the_base_layers_picture_tells() {
    const TRAIL: u8 = 1;
    const IDR_N_LP: u8 = 20;
    let afresh = |units: &[Vec<u8>]| {
        keyframes(Codec::Hevc, Framing::Sized(4)).starts_afresh(&sized(units, 4))
    };
    assert!(!afresh(&[unit(IDR_N_LP, 1, &[1]), unit(TRAIL, 0, &[2])]));
    assert!(afresh(&[unit(TRAIL, 1, &[1]), unit(IDR_N_LP, 0, &[2])]));
}

/// The first slice tells: an access unit of one picture has slices of one
/// kind.
#[test]
fn its_first_slice_tells() {
    let units = [avc(1, &[1]), avc(IDR, &[2])];
    assert!(!keyframes(Codec::H264, Framing::Sized(4)).starts_afresh(&sized(&units, 4)));
    let units = [avc(IDR, &[1]), avc(1, &[2])];
    assert!(keyframes(Codec::H264, Framing::Sized(4)).starts_afresh(&sized(&units, 4)));
}

#[test]
fn a_packet_with_no_slice_or_that_cant_be_read_doesnt_start_afresh() {
    let h264 = keyframes(Codec::H264, Framing::Sized(4));
    let hevc = keyframes(Codec::Hevc, Framing::Sized(4));
    assert!(!h264.starts_afresh(&[]));
    assert!(!hevc.starts_afresh(&[]));
    let headers: Vec<_> = AVC_HEADERS.iter().map(|&h| avc(h, &[1])).collect();
    assert!(!h264.starts_afresh(&sized(&headers, 4)), "no slice");
    let headers: Vec<_> = HEVC_HEADERS.iter().map(|&h| unit(h, 0, &[1])).collect();
    assert!(!hevc.starts_afresh(&sized(&headers, 4)), "no slice");

    // An IDR whose size runs past the packet's end.
    let mut cut = sized(&[avc(IDR, &[1, 2, 3])], 4);
    cut.pop();
    assert!(!h264.starts_afresh(&cut));
    let mut cut = sized(&[unit(20, 0, &[1, 2, 3])], 4);
    cut.pop();
    assert!(!hevc.starts_afresh(&cut));

    // Empty units, sized and between start codes.
    assert!(!h264.starts_afresh(&[0, 0, 0, 0, 0, 0, 0, 0]));
    let start_codes = keyframes(Codec::H264, Framing::StartCodes);
    assert!(!start_codes.starts_afresh(&[0, 0, 1, 0, 0, 1]));
}

#[test]
fn an_h264_picture_is_referred_to_unless_its_nal_ref_idc_is_0() {
    for ref_idc in 0..4u8 {
        for kind in 1..=5 {
            let slice = |body: &[u8]| {
                let mut unit = vec![ref_idc << 5 | kind];
                unit.extend(body);
                unit
            };
            let mut units: Vec<_> = AVC_HEADERS.iter().map(|&h| avc(h, &[1, 2])).collect();
            units.extend([slice(&[3, 4, 5]), slice(&[6])]);
            for (framing, packet) in framings(&units) {
                assert_eq!(
                    keyframes(Codec::H264, framing).referred_to(&packet),
                    ref_idc != 0,
                    "a slice of kind {kind}, nal_ref_idc {ref_idc}, {framing:?}"
                );
            }
        }
    }
}

#[test]
fn an_hevc_picture_is_referred_to_unless_its_a_sub_layer_non_reference_one() {
    // TRAIL_N, TSA_N, STSA_N, RADL_N, RASL_N and those reserved alike.
    let not = [0, 2, 4, 6, 8, 10, 12, 14];
    for kind in 0..=31 {
        let mut units: Vec<_> = HEVC_HEADERS.iter().map(|&h| unit(h, 0, &[1, 2])).collect();
        units.push(unit(kind, 0, &[3, 4, 5]));
        for (framing, packet) in framings(&units) {
            assert_eq!(
                keyframes(Codec::Hevc, framing).referred_to(&packet),
                !not.contains(&kind),
                "a slice of kind {kind}, {framing:?}"
            );
        }
    }
    // The base layer's tells.
    let packet = sized(&[unit(1, 1, &[1]), unit(0, 0, &[2])], 4);
    assert!(!keyframes(Codec::Hevc, Framing::Sized(4)).referred_to(&packet));
}

#[test]
fn a_packet_with_no_slice_or_that_cant_be_read_may_be_referred_to() {
    let h264 = keyframes(Codec::H264, Framing::Sized(4));
    let hevc = keyframes(Codec::Hevc, Framing::Sized(4));
    assert!(h264.referred_to(&[]));
    assert!(hevc.referred_to(&[]));
    let headers: Vec<_> = AVC_HEADERS.iter().map(|&h| avc(h & 0x1f, &[1])).collect();
    assert!(h264.referred_to(&sized(&headers, 4)), "no slice");
    let mut cut = sized(&[vec![1, 1, 2, 3]], 4);
    cut.pop();
    assert!(h264.referred_to(&cut), "cut short");
}

/// H.264 or HEVC, framed as its extradata says, as FFmpeg reads it; no
/// other codec.
#[test]
fn it_is_for_h264_and_hevc_framed_as_their_extradata_says() {
    let made = |id: codec::Id, extradata: &[u8]| {
        let mut parameters = codec::Parameters::new();
        // SAFETY: the parameters are freshly allocated.
        unsafe { (*parameters.as_mut_ptr()).codec_id = id.into() };
        let parameters = ffmpeg_safe::with_extradata(&parameters, extradata).unwrap();
        Keyframes::of(&parameters).map(|keyframes| (keyframes.codec, keyframes.framing))
    };
    // An avcC of two-byte sizes.
    let avcc = [1, 0x64, 0, 0x28, 0xfd, 0xe1, 0, 0];
    assert_eq!(
        made(codec::Id::H264, &avcc),
        Some((Codec::H264, Framing::Sized(2)))
    );
    let annex_b = start_coded(&[avc(7, &[0x64, 0, 0x28])]);
    assert_eq!(
        made(codec::Id::H264, &annex_b),
        Some((Codec::H264, Framing::StartCodes))
    );
    assert_eq!(
        made(codec::Id::H264, &[]),
        Some((Codec::H264, Framing::StartCodes))
    );
    let annex_b = start_coded(&[unit(32, 0, &[1, 2])]);
    assert_eq!(
        made(codec::Id::HEVC, &annex_b),
        Some((Codec::Hevc, Framing::StartCodes))
    );
    for other in [
        codec::Id::MPEG2VIDEO,
        codec::Id::VP9,
        codec::Id::AV1,
        codec::Id::PRORES,
    ] {
        assert_eq!(made(other, &avcc), None, "{other:?}");
    }
}
