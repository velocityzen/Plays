//! Which of an H.264 or HEVC stream's keyframes decoding can go on from
//! after a seek with what it decoded before left as it was: those nothing
//! decoded from on refers past. VideoToolbox keeps the frames it refers to
//! through FFmpeg's flush, so a decoder there is kept on one of those, and
//! opened again on any other, an open GOP's H.264 I-frame.

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

use super::base_layer::{Framing, layer, units};

/// Tells which of a stream's keyframes start afresh.
#[derive(Debug)]
pub(super) struct Keyframes {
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
    /// For an H.264 or HEVC stream; `None` for any other.
    pub(super) fn of(parameters: &codec::Parameters) -> Option<Self> {
        let extradata = ffmpeg_safe::extradata(parameters);
        let (codec, framing) = match parameters.id() {
            codec::Id::H264 => (Codec::H264, Framing::of_avc(extradata)),
            codec::Id::HEVC => (Codec::Hevc, Framing::of(extradata)),
            _ => return None,
        };
        Some(Self { codec, framing })
    }

    /// Whether the picture in `packet` starts afresh, its leading pictures
    /// passed over: an H.264 IDR, or an HEVC IRAP; by the kind of its first
    /// slice, of its base layer. Not a packet with no slice, or one that
    /// can't be read.
    pub(super) fn starts_afresh(&self, packet: &[u8]) -> bool {
        units(packet, self.framing)
            .and_then(|units| units.iter().find_map(|unit| self.slice(unit)))
            .is_some_and(|kind| match self.codec {
                Codec::H264 => kind == IDR,
                Codec::Hevc => IRAP.contains(&kind),
            })
    }

    /// Whether the picture in `packet` closes off those before it: none
    /// decoded from it on refers to one before it, nor shows before one,
    /// so a decoder that's decoded none of those decodes and shows all
    /// it should from there. An H.264 IDR, or an HEVC IDR or BLA; by the
    /// kind of its first slice, of its base layer.
    pub(super) fn closes(&self, packet: &[u8]) -> bool {
        units(packet, self.framing)
            .and_then(|units| units.iter().find_map(|unit| self.slice(unit)))
            .is_some_and(|kind| match self.codec {
                Codec::H264 => kind == IDR,
                Codec::Hevc => CLOSED.contains(&kind),
            })
    }

    /// Whether the picture in `packet` may be referred to by others, and
    /// so is decoded on the way to a seek's target: not an H.264 picture
    /// not for reference (`nal_ref_idc` 0), nor an HEVC sub-layer
    /// non-reference one (a kind under 16 and even), which FFmpeg passes
    /// over there (`Discard::NonReference`); by its first slice, of its
    /// base layer. One with no slice, or that can't be read, may be.
    pub(super) fn referred_to(&self, packet: &[u8]) -> bool {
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
