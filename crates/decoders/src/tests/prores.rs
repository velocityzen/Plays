use std::collections::HashSet;

use ffmpeg::ffi;

use super::*;
use crate::testing::{PRORES, clip, ignored, parameters};

/// Parameters of `id`, tagged `tag`, of pictures in `format`.
fn made(id: codec::Id, format: ffi::AVPixelFormat, tag: &[u8; 4]) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: plain numbers of parameters of our own.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
        (*raw).codec_id = id.into();
        (*raw).format = format as i32;
        (*raw).codec_tag = u32::from_le_bytes(*tag);
    }
    parameters
}

#[test]
fn each_kind_is_named_by_a_fourcc_of_its_own_and_raw_hq_is_raw() {
    let mut fourccs = HashSet::new();
    for kind in ProRes::ALL {
        assert_eq!(ProRes::of_fourcc(kind.fourcc()), Some(kind));
        assert!(fourccs.insert(kind.fourcc()), "{kind:?}");
    }
    assert_eq!(ProRes::of_fourcc(*b"aprh"), Some(ProRes::Raw));
    for other in [b"avc1", b"hvc1", b"APCN", b"apc ", b"\0\0\0\0"] {
        assert_eq!(ProRes::of_fourcc(*other), None, "{other:?}");
    }
}

#[test]
fn a_files_kind_is_as_its_fourcc_says_and_another_codec_has_none() {
    for (name, kind) in PRORES {
        let Some(path) = ignored(name) else {
            continue;
        };
        let parameters = parameters(&path);
        assert_eq!(ProRes::of(&parameters), Some(kind), "{name}");
        assert_eq!(kind.id(), parameters.id(), "{name}");
    }
    assert_eq!(ProRes::of(&parameters(&clip())), None);
}

/// ProRes its container tags none for (MKV) is of the kind it's decoded
/// as: 4444 for 4:4:4 pictures and 422 HQ for 4:2:2, none for others.
#[test]
fn untagged_prores_is_of_the_kind_it_is_decoded_as() {
    use ffi::AVPixelFormat::*;
    let none = b"\0\0\0\0";
    let of = |format, tag| ProRes::of(&made(codec::Id::PRORES, format, tag));
    assert_eq!(of(AV_PIX_FMT_YUVA444P12LE, none), Some(ProRes::P4444));
    assert_eq!(of(AV_PIX_FMT_YUV422P10LE, none), Some(ProRes::Hq));
    assert_eq!(of(AV_PIX_FMT_YUV411P, none), None);
    assert_eq!(of(AV_PIX_FMT_YUV422P10LE, b"apcs"), Some(ProRes::Lt));
    assert_eq!(of(AV_PIX_FMT_YUV422P10LE, b"avc1"), None);
    let h264 = made(codec::Id::H264, AV_PIX_FMT_YUV422P10LE, b"apcn");
    assert_eq!(ProRes::of(&h264), None);
}
