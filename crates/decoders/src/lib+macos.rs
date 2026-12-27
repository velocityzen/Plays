//! Hardware decoding with VideoToolbox.

use ffmpeg::codec;
use ffmpeg::ffi::{self, AVHWDeviceType as Kind};
use ffmpeg_next as ffmpeg;

/// The device types to try, with the best one first.
pub const KINDS: &[Kind] = &[Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX];

/// This is `true` on macOS, because a flush of FFmpeg does not clear the
/// frames that VideoToolbox keeps.
pub const KEEPS_REFERENCES: bool = true;

/// This is `true` on macOS. More threads do not make VideoToolbox faster, and
/// each one delays the frames by one packet.
pub const ONE_AT_A_TIME: bool = true;

/// Returns `true` if hardware of the type `kind` can decode the codec `id`.
///
/// VideoToolbox gives this information only for AV1. For other codecs the
/// result is `true`, and the decoder finds out at its first frame.
pub fn decodes(id: codec::Id, kind: Kind) -> bool {
    #[link(name = "VideoToolbox", kind = "framework")]
    unsafe extern "C" {
        fn VTIsHardwareDecodeSupported(codec_type: u32) -> u8;
    }
    let codec_type = match id {
        codec::Id::AV1 => u32::from_be_bytes(*b"av01"),
        _ => return true,
    };
    // SAFETY: a plain query.
    kind != Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX
        || unsafe { VTIsHardwareDecodeSupported(codec_type) } != 0
}

/// The codec type VideoToolbox is asked of for `id`, of the kind `fourcc`
/// names where it names one: ProRes by the FourCC of its kind alone, and
/// none for a codec another Plays isn't told of.
pub(crate) fn asked_of(id: codec::Id, fourcc: Option<[u8; 4]>) -> Option<[u8; 4]> {
    match (id, fourcc) {
        (codec::Id::PRORES | codec::Id::PRORES_RAW, Some(fourcc)) => Some(fourcc),
        (codec::Id::H264, None) => Some(*b"avc1"),
        (codec::Id::HEVC, None) => Some(*b"hvc1"),
        (codec::Id::AV1, None) => Some(*b"av01"),
        (codec::Id::VP9, None) => Some(*b"vp09"),
        _ => None,
    }
}

/// Returns `true` if VideoToolbox can decode a codec on the GPU.
///
/// `fourcc` is the kind of ProRes, and `None` for other codecs. For VP9, the
/// function first registers the additional decoder of macOS, which each app
/// must do itself.
pub fn says_decodes(
    id: codec::Id,
    fourcc: Option<[u8; 4]>,
    kind: Kind,
    _: *mut ffi::AVBufferRef,
) -> bool {
    #[link(name = "VideoToolbox", kind = "framework")]
    unsafe extern "C" {
        fn VTIsHardwareDecodeSupported(codec_type: u32) -> u8;
        fn VTRegisterSupplementalVideoDecoderIfAvailable(codec_type: u32);
    }
    let Some(codec_type) = asked_of(id, fourcc) else {
        return false;
    };
    let codec_type = u32::from_be_bytes(codec_type);
    if kind != Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX {
        return false;
    }
    // SAFETY: plain queries; registering again does nothing.
    unsafe {
        if id == codec::Id::VP9 {
            VTRegisterSupplementalVideoDecoderIfAvailable(codec_type);
        }
        VTIsHardwareDecodeSupported(codec_type) != 0
    }
}
