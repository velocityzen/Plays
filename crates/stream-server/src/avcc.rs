//! Parameter sets for the keyframes of H.264 video in MPEG-TS.
//!
//! Parameter sets are the settings that a decoder needs before the first
//! picture. In MP4 and Matroska, they are in the header of the file (the avcC
//! record), but MPEG-TS has no such header. FFmpeg adds them only to IDR
//! pictures, and a segment can also start with another kind of keyframe.
//! Without the parameter sets, a device shows nothing of such a segment. This
//! module adds them.

use ffmpeg::packet::{Mut as _, Ref as _};
use ffmpeg::{Packet, codec, ffi};
use ffmpeg_next as ffmpeg;

/// H.264's NAL unit types: a slice of an IDR picture, a sequence and a
/// picture parameter set, and an access unit delimiter.
const IDR: u8 = 5;
const SPS: u8 = 7;
const PPS: u8 = 8;
const DELIMITER: u8 = 9;

/// A stream's parameter sets, to give its keyframes.
pub(crate) struct ParameterSets {
    /// How many bytes the length before each NAL unit of its packets has.
    length_size: usize,
    /// Them all, as its packets would have them.
    units: Vec<u8>,
}

impl ParameterSets {
    /// Those of an H.264 stream whose extradata is a record that has some.
    pub(crate) fn of(parameters: &codec::Parameters) -> Option<Self> {
        if parameters.id() != codec::Id::H264 {
            return None;
        }
        Self::read(ffmpeg_safe::extradata(parameters))
    }

    fn read(record: &[u8]) -> Option<Self> {
        let (&[version, _, _, _, sizes], mut rest) = record.split_first_chunk::<5>()?;
        if version != 1 {
            return None;
        }
        let length_size = usize::from(sizes & 3) + 1;
        let mut units = Vec::new();
        // How many sequence parameter sets, in five bits, and they; then
        // the picture parameter sets.
        for bits in [0x1f, 0xff] {
            let (&count, after) = rest.split_first()?;
            rest = after;
            for _ in 0..count & bits {
                let (&length, after) = rest.split_first_chunk::<2>()?;
                let length = u16::from_be_bytes(length);
                let (unit, after) = after.split_at_checked(length.into())?;
                rest = after;
                let length = u32::from(length).to_be_bytes();
                let (over, length) = length.split_at(length.len() - length_size);
                if over.iter().any(|byte| *byte != 0) {
                    // Longer than its packets can say.
                    return None;
                }
                units.extend(length);
                units.extend(unit);
            }
        }
        (!units.is_empty()).then_some(Self { length_size, units })
    }

    /// `packet`, a keyframe, with them, where it's one FFmpeg adds none to
    /// and that lacks them; none where it isn't, or can't be read.
    pub(crate) fn given(&self, packet: &Packet) -> Option<Packet> {
        let data = packet.data()?;
        let (before, after) = data.split_at(self.place(data)?);
        let mut given = Packet::copy(&[before, &self.units, after].concat());
        // SAFETY: both packets are valid; this copies timestamps, flags,
        // the stream's index and side data, not the data.
        let copied = unsafe { ffi::av_packet_copy_props(given.as_mut_ptr(), packet.as_ptr()) };
        (copied >= 0).then_some(given)
    }

    /// Where in a keyframe's `data` they go: first, but for a delimiter.
    fn place(&self, data: &[u8]) -> Option<usize> {
        let (mut at, mut rest) = (0, data);
        let (mut sequence, mut picture) = (false, false);
        loop {
            let (length, after) = rest.split_at_checked(self.length_size)?;
            let length = (length.iter()).fold(0, |length, byte| length << 8 | usize::from(*byte));
            let (unit, after) = after.split_at_checked(length)?;
            match unit.first()? & 0x1f {
                IDR => return None,
                // A slice of any other: the picture itself.
                1..IDR => return (!(sequence && picture)).then_some(at),
                SPS => sequence = true,
                PPS => picture = true,
                DELIMITER if rest.len() == data.len() => at = data.len() - after.len(),
                _ => {}
            }
            rest = after;
        }
    }
}

#[cfg(test)]
#[path = "tests/avcc.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/avcc_properties.rs"]
mod properties;
