//! FFmpeg's `eia_608` decoder's side of CEA-608 captions read from a
//! video's own packets: parameters for it, and a packet of a picture's
//! pairs, made once and filled afresh for each picture.

use ffmpeg_next::{Packet, codec, ffi};

/// The most bytes of pairs a packet holds: a picture's 32 pairs.
const MOST: usize = 96;

/// Parameters for FFmpeg's `eia_608` decoder.
pub fn caption_parameters() -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: the parameters were just allocated, and are owned here; the
    // type and id set are FFmpeg's own.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_SUBTITLE;
        (*raw).codec_id = ffi::AVCodecID::AV_CODEC_ID_EIA_608;
    }
    parameters
}

/// A packet of a picture's pairs, for the `eia_608` decoder: past them,
/// zeros, which it skips as pairs that aren't valid.
pub struct CaptionPacket(Packet);

impl Default for CaptionPacket {
    fn default() -> Self {
        Self(Packet::new(MOST))
    }
}

impl CaptionPacket {
    /// The packet of `pairs`, their first 96 bytes, of a picture shown at
    /// `pts`.
    pub fn of(&mut self, pairs: &[u8], pts: i64) -> &Packet {
        if let Some(data) = self.0.data_mut() {
            let length = pairs.len().min(data.len());
            data[..length].copy_from_slice(&pairs[..length]);
            data[length..].fill(0);
        }
        // The decoder reads no other time.
        self.0.set_pts(Some(pts));
        &self.0
    }
}

#[cfg(test)]
#[path = "tests/captions.rs"]
mod tests;
