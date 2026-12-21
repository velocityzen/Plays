//! How a speaker's sound is coded: PCM, or ALAC, lossless in about half
//! the bytes. AirPlay 1 names a codec by `cn` in the speaker's record and
//! by the ANNOUNCE's `rtpmap`; AirPlay 2 by the stream SETUP's `ct` and a
//! bit of its `audioFormat`.

use crate::alac;
use crate::rtp;

/// `cn`'s numbers for them.
const CN_PCM: u8 = 0;
const CN_ALAC: u8 = 1;

/// A codec of 16-bit stereo at 44.1 kHz.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    /// The samples as they are, big-endian.
    Pcm,
    /// Apple Lossless.
    Alac,
}

impl Codec {
    /// What to send a speaker that takes `codecs`, as its `cn` lists them:
    /// ALAC where it takes it, as iTunes sends it; PCM where it lists that,
    /// or lists none, as a speaker found only on `_airplay._tcp` does. None
    /// where it takes neither.
    pub fn for_speaker(codecs: &[u8]) -> Option<Self> {
        if codecs.contains(&CN_ALAC) {
            Some(Self::Alac)
        } else if codecs.is_empty() || codecs.contains(&CN_PCM) {
            Some(Self::Pcm)
        } else {
            None
        }
    }

    /// AirPlay 2's compression type, `ct`.
    pub(crate) fn compression_type(self) -> u64 {
        match self {
            Self::Pcm => 1,
            Self::Alac => 2,
        }
    }

    /// Its bit in AirPlay 2's `audioFormat`.
    pub(crate) fn audio_format(self) -> u64 {
        match self {
            Self::Pcm => 1 << 11,
            Self::Alac => 1 << 18,
        }
    }

    /// What the ANNOUNCE's `rtpmap` names it.
    pub(crate) fn rtpmap(self) -> &'static str {
        match self {
            Self::Pcm => "L16/44100/2",
            Self::Alac => "AppleLossless",
        }
    }

    /// A packet's interleaved samples, coded.
    pub(crate) fn encode(self, samples: &[i16]) -> Vec<u8> {
        match self {
            Self::Pcm => rtp::payload(samples),
            Self::Alac => alac::encode(samples),
        }
    }

    /// A packet's samples back: none where it isn't what this codes.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn decode(self, payload: &[u8]) -> Option<Vec<i16>> {
        match self {
            Self::Pcm => Some(rtp::receiver::samples(payload)),
            Self::Alac => alac::decode(payload),
        }
    }

    /// The codec of AirPlay 2's `ct`.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_compression_type(ct: u64) -> Option<Self> {
        [Self::Pcm, Self::Alac]
            .into_iter()
            .find(|codec| codec.compression_type() == ct)
    }

    /// The codec an ANNOUNCE's `rtpmap` names, after its payload type.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_rtpmap(rtpmap: &str) -> Option<Self> {
        let name = rtpmap.split_whitespace().nth(1)?;
        [Self::Pcm, Self::Alac]
            .into_iter()
            .find(|codec| codec.rtpmap() == name)
    }
}

#[cfg(test)]
#[path = "tests/codec.rs"]
mod tests;
