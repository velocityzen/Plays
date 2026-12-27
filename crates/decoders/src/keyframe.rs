//! Finds the keyframes of H.264 and HEVC streams where decoding can start
//! without earlier frames.
//!
//! This is important after a seek. Some decoders, such as VideoToolbox, keep
//! their old reference frames after a flush. Such a decoder can continue only
//! at a keyframe after which no picture refers to an earlier one. At other
//! keyframes, such as the I-frames of an open GOP in H.264, it must be opened
//! again. An open GOP is a group of pictures that can refer to the group
//! before it.

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

use crate::base_layer::{Framing, layer, units};

/// Examines the packets of one H.264 or HEVC stream.
///
/// All methods look at the first slice of the base layer in a packet. A slice
/// is a part of a picture.
#[derive(Debug)]
pub struct Keyframes {
    codec: Codec,
    framing: Framing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    H264,
    Hevc,
}

/// H.264's IDR slices.
const IDR: u8 = 5;

/// HEVC's IRAP slices, by which decoding may start: BLA (16 to 18), IDR (19
/// and 20) and CRA (21). Of these the CRA alone has pictures after it
/// referring to frames before it: its leading pictures, which aren't
/// decoded after a seek.
const IRAP: std::ops::RangeInclusive<u8> = 16..=21;

/// HEVC's IRAP slices but the CRA: BLA, whose leading pictures that refer
/// to frames before it are never shown, and IDR, which has none.
const CLOSED: std::ops::RangeInclusive<u8> = 16..=20;

impl Keyframes {
    /// Creates a value for a stream. Returns `None` if the stream is not H.264
    /// or HEVC.
    pub fn of(parameters: &codec::Parameters) -> Option<Self> {
        let extradata = ffmpeg_safe::extradata(parameters);
        let (codec, framing) = match parameters.id() {
            codec::Id::H264 => (Codec::H264, Framing::of_avc(extradata)),
            codec::Id::HEVC => (Codec::Hevc, Framing::of(extradata)),
            _ => return None,
        };
        Some(Self { codec, framing })
    }

    /// Returns `true` if decoding can start at `packet`, apart from its
    /// leading pictures.
    ///
    /// Leading pictures come after the keyframe in the stream, but are shown
    /// before it. They can refer to earlier frames, and are not decoded after
    /// a seek. The result is `true` for an IDR picture of H.264, and for an
    /// IDR, BLA or CRA picture of HEVC. It is `false` for a packet without a
    /// slice, or one that cannot be read.
    pub fn starts_afresh(&self, packet: &[u8]) -> bool {
        self.starts_with(packet, IRAP)
    }

    /// Returns `true` if all pictures from `packet` on are independent of the
    /// pictures before it.
    ///
    /// A new decoder can then start at this packet without the loss of a
    /// picture. The result is `true` for an IDR picture of H.264, and for an
    /// IDR or BLA picture of HEVC. It is `false` for a packet without a slice,
    /// or one that cannot be read.
    pub fn closes(&self, packet: &[u8]) -> bool {
        self.starts_with(packet, CLOSED)
    }

    /// Whether the first slice in `packet`, of its base layer, is an H.264
    /// IDR's, or of one of HEVC's kinds `hevc`.
    fn starts_with(&self, packet: &[u8], hevc: std::ops::RangeInclusive<u8>) -> bool {
        units(packet, self.framing)
            .and_then(|units| units.iter().find_map(|unit| self.slice(unit)))
            .is_some_and(|kind| match self.codec {
                Codec::H264 => kind == IDR,
                Codec::Hevc => hevc.contains(&kind),
            })
    }

    /// Returns `true` if other pictures can refer to the picture in `packet`.
    ///
    /// Such a picture must be decoded on the way to the target of a seek. All
    /// others can be left out, as FFmpeg does with `Discard::NonReference`.
    /// The result is also `true` for a packet without a slice, or one that
    /// cannot be read.
    pub fn referred_to(&self, packet: &[u8]) -> bool {
        let Some((kind, &header)) = units(packet, self.framing).and_then(|units| {
            (units.iter()).find_map(|unit| Some((self.slice(unit)?, unit.first()?)))
        }) else {
            return true;
        };
        match self.codec {
            Codec::H264 => header & 0x60 != 0,
            Codec::Hevc => kind >= 16 || kind % 2 == 1,
        }
    }

    /// The kind of `unit` if it's a slice of a picture of the base layer.
    fn slice(&self, unit: &[u8]) -> Option<u8> {
        let &first = unit.first()?;
        let (kind, slices) = match self.codec {
            // Coded slices, of IDRs or not, and their partitions.
            Codec::H264 => (first & 0x1f, 1..=5),
            Codec::Hevc if layer(unit) != 0 => return None,
            Codec::Hevc => (first >> 1 & 0x3f, 0..=31),
        };
        slices.contains(&kind).then_some(kind)
    }
}

#[cfg(test)]
#[path = "tests/keyframe.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/keyframe_properties.rs"]
mod properties;
