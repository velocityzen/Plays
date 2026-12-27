//! Input for the `eia_608` decoder of FFmpeg. It decodes CEA-608 closed
//! captions, which come from the packets of a video stream.

use ffmpeg_next::{Packet, codec, ffi};

/// The most bytes of pairs a packet holds: a picture's 32 pairs.
const MAX_BYTES: usize = 96;

/// Returns the parameters for the `eia_608` decoder of FFmpeg.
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

/// A packet with the caption bytes of one picture, for the `eia_608` decoder.
///
/// The packet is allocated once and used again for each picture. The bytes
/// after the captions are zeros, which the decoder ignores.
pub struct CaptionPacket(Packet);

impl Default for CaptionPacket {
    fn default() -> Self {
        Self(Packet::new(MAX_BYTES))
    }
}

impl CaptionPacket {
    /// Fills the packet with the caption bytes `pairs` of the picture that is
    /// shown at `pts`, and returns it.
    ///
    /// The packet holds 96 bytes at most. The function ignores all bytes after
    /// that. The content stays valid until the next call.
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
