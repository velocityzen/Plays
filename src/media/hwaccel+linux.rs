//! VA-API, CUDA and VDPAU.

use ffmpeg::codec;
use ffmpeg::ffi::AVHWDeviceType as Kind;
use ffmpeg_next as ffmpeg;

/// Device types to try, best first.
pub const KINDS: &[Kind] = &[
    Kind::AV_HWDEVICE_TYPE_VAAPI,
    Kind::AV_HWDEVICE_TYPE_CUDA,
    Kind::AV_HWDEVICE_TYPE_VDPAU,
];

/// Whether the hardware of `kind` decodes `id`: it isn't known before
/// decoding, which falls back to software at the first error.
pub fn decodes(_: codec::Id, _: Kind) -> bool {
    true
}
