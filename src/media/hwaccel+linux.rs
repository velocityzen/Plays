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

/// FFmpeg hands each of them the frames it refers to, which its flush lets
/// go of.
pub const KEEPS_REFERENCES: bool = false;

/// Whether the hardware decodes a frame at a time, so FFmpeg's threads
/// only hold frames back: not known of these.
pub const ONE_AT_A_TIME: bool = false;

/// Whether the hardware of `kind` decodes `id`: it isn't known before
/// decoding, which falls back to software at the first error.
pub fn decodes(_: codec::Id, _: Kind) -> bool {
    true
}
