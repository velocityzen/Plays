//! How a speaker's sound is coded: its codec, PCM or ALAC (lossless in
//! about half the bytes), its rate, its depth and its channels. AirPlay 1
//! names a codec by `cn` in the speaker's record and by the ANNOUNCE's
//! `rtpmap`, and takes 16-bit stereo at 44.1 kHz alone. AirPlay 2 names a
//! format by a bit of the stream SETUP's `audioFormat`, and its codec by
//! `ct`; a speaker lists the formats it takes as such bits in `GET /info`.

use std::fmt;

use plist::{Dictionary, Value};

use crate::alac;

/// `cn`'s numbers for them.
const CN_PCM: u8 = 0;
const CN_ALAC: u8 = 1;

/// The largest 16-bit and 24-bit samples, and one past them.
const FULL_16: f32 = 32_768.0;
const FULL_24: f32 = 8_388_608.0;

/// A codec.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Codec {
    /// The samples as they are, big-endian.
    Pcm,
    /// Apple Lossless.
    Alac,
}

/// A format a speaker's sound goes in: a codec at a rate, in a depth, in
/// mono or stereo. Those Plays sends are in `Format::ALL`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Format {
    codec: Codec,
    rate: u32,
    bits: u8,
    channels: u8,
    /// Its bit in AirPlay 2's `audioFormat`.
    bit: u8,
}

const fn pcm(rate: u32, bits: u8, channels: u8, bit: u8) -> Format {
    Format {
        codec: Codec::Pcm,
        rate,
        bits,
        channels,
        bit,
    }
}

impl Format {
    /// ALAC, 16-bit stereo at 44.1 kHz: what every speaker that takes
    /// ALAC takes.
    pub const ALAC: Self = Self {
        codec: Codec::Alac,
        rate: 44_100,
        bits: 16,
        channels: 2,
        bit: 18,
    };
    /// PCM, 16-bit stereo at 44.1 kHz: what every speaker takes.
    pub const PCM: Self = pcm(44_100, 16, 2, 11);

    /// Every format Plays sends, the best first: lossless stereo at 44.1
    /// kHz and up, the deeper and the faster first, ALAC before PCM of the
    /// same; then mono at those rates; then the lower rates, stereo before
    /// mono at each, as losing the highs is worse than losing the stereo.
    pub const ALL: [Self; 17] = [
        pcm(48_000, 24, 2, 17),
        pcm(44_100, 24, 2, 13),
        pcm(48_000, 16, 2, 15),
        Self::ALAC,
        Self::PCM,
        pcm(48_000, 24, 1, 16),
        pcm(44_100, 24, 1, 12),
        pcm(48_000, 16, 1, 14),
        pcm(44_100, 16, 1, 10),
        pcm(32_000, 16, 2, 9),
        pcm(32_000, 16, 1, 8),
        pcm(24_000, 16, 2, 7),
        pcm(24_000, 16, 1, 6),
        pcm(16_000, 16, 2, 5),
        pcm(16_000, 16, 1, 4),
        pcm(8_000, 16, 2, 3),
        pcm(8_000, 16, 1, 2),
    ];

    pub fn codec(self) -> Codec {
        self.codec
    }

    /// Frames a second.
    pub fn rate(self) -> u32 {
        self.rate
    }

    /// Bits a sample.
    pub fn bits(self) -> u8 {
        self.bits
    }

    pub fn channels(self) -> u8 {
        self.channels
    }

    /// The next format down in `ALL`, if any.
    pub fn below(self) -> Option<Self> {
        let at = Self::ALL.iter().position(|format| *format == self)?;
        Self::ALL.get(at + 1).copied()
    }

    /// What it's kept as: such as `PCM/48000/24/2`.
    pub fn name(self) -> String {
        let codec = match self.codec {
            Codec::Pcm => "PCM",
            Codec::Alac => "ALAC",
        };
        format!("{codec}/{}/{}/{}", self.rate, self.bits, self.channels)
    }

    /// The format kept as `name`, if Plays sends it.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.name() == name)
    }

    /// The formats of `ALL` among AirPlay 2's `audioFormat` bits in
    /// `formats`, the best first.
    pub fn among(formats: u64) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|format| formats & format.audio_format() != 0)
            .collect()
    }

    /// The formats of a speaker whose `cn` lists `codecs`, the best first:
    /// ALAC where it takes it, as iTunes sends it; PCM where it lists that,
    /// or lists none, as a speaker found only on `_airplay._tcp` does.
    /// None where it takes neither.
    pub fn for_codecs(codecs: &[u8]) -> Vec<Self> {
        let mut formats = Vec::new();
        if codecs.contains(&CN_ALAC) {
            formats.push(Self::ALAC);
        }
        if codecs.is_empty() || codecs.contains(&CN_PCM) {
            formats.push(Self::PCM);
        }
        formats
    }

    /// The formats a speaker's `GET /info` says it takes as realtime
    /// sound, the best first: `supportedFormats`' `audioStream`, as
    /// Shairport Sync lists them, or else every `audioInputFormats` of
    /// `audioFormats`, as an Apple TV does. None where it says neither.
    pub fn listed_in(info: &Dictionary) -> Option<Vec<Self>> {
        let unsigned = |value: Option<&Value>| value.and_then(Value::as_unsigned_integer);
        let realtime = info
            .get("supportedFormats")
            .and_then(Value::as_dictionary)
            .and_then(|formats| unsigned(formats.get("audioStream")));
        let formats = realtime.or_else(|| {
            let listed = info.get("audioFormats")?.as_array()?;
            Some(
                listed
                    .iter()
                    .filter_map(Value::as_dictionary)
                    .filter_map(|format| unsigned(format.get("audioInputFormats")))
                    .fold(0, |all, formats| all | formats),
            )
        })?;
        Some(Self::among(formats))
    }

    /// AirPlay 2's compression type, `ct`.
    pub(crate) fn compression_type(self) -> u64 {
        match self.codec {
            Codec::Pcm => 1,
            Codec::Alac => 2,
        }
    }

    /// Its bit in AirPlay 2's `audioFormat`, as `GET /info` lists it.
    pub fn audio_format(self) -> u64 {
        1 << self.bit
    }

    /// What the ANNOUNCE's `rtpmap` names it, for the formats AirPlay 1
    /// takes.
    pub(crate) fn rtpmap(self) -> Option<&'static str> {
        match self {
            Self::PCM => Some("L16/44100/2"),
            Self::ALAC => Some("AppleLossless"),
            _ => None,
        }
    }

    /// A packet's frames, interleaved stereo from -1 to 1, coded: mixed to
    /// mono for a mono format, rounded to its depth, louder held at full.
    pub(crate) fn encode(self, samples: &[f32]) -> Vec<u8> {
        let mono: Vec<f32>;
        let samples = if self.channels == 1 {
            mono = samples
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[left, right]| (left + right) / 2.0)
                .collect();
            &mono
        } else {
            samples
        };
        match (self.codec, self.bits) {
            (Codec::Alac, _) => {
                let samples: Vec<i16> = samples.iter().map(|&sample| to_16(sample)).collect();
                alac::encode(&samples)
            }
            (Codec::Pcm, 24) => samples
                .iter()
                .flat_map(|&sample| {
                    let [_, high, middle, low] = to_24(sample).to_be_bytes();
                    [high, middle, low]
                })
                .collect(),
            (Codec::Pcm, _) => samples
                .iter()
                .flat_map(|&sample| to_16(sample).to_be_bytes())
                .collect(),
        }
    }

    /// A packet's samples back, interleaved, from -1 to 1: none where it
    /// isn't what this codes.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn decode(self, payload: &[u8]) -> Option<Vec<f32>> {
        match (self.codec, self.bits) {
            (Codec::Alac, _) => Some(
                alac::decode(payload)?
                    .into_iter()
                    .map(|sample| f32::from(sample) / FULL_16)
                    .collect(),
            ),
            (Codec::Pcm, 24) => Some(
                payload
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&[high, middle, low]| {
                        // Shifted down from the top, which keeps its sign.
                        let sample = i32::from_be_bytes([high, middle, low, 0]) >> 8;
                        sample as f32 / FULL_24
                    })
                    .collect(),
            ),
            (Codec::Pcm, _) => Some(
                payload
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| f32::from(i16::from_be_bytes(pair)) / FULL_16)
                    .collect(),
            ),
        }
    }

    /// The format whose bit AirPlay 2's `audioFormat` is, if Plays sends
    /// it.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_audio_format(format: u64) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|known| known.audio_format() == format)
    }

    /// The 44.1 kHz 16-bit stereo format of AirPlay 2's `ct`, for a SETUP
    /// without `audioFormat`.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_compression_type(ct: u64) -> Option<Self> {
        [Self::PCM, Self::ALAC]
            .into_iter()
            .find(|format| format.compression_type() == ct)
    }

    /// The format an ANNOUNCE's `rtpmap` names, after its payload type.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_rtpmap(rtpmap: &str) -> Option<Self> {
        let name = rtpmap.split_whitespace().nth(1)?;
        [Self::PCM, Self::ALAC]
            .into_iter()
            .find(|format| format.rtpmap() == Some(name))
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let codec = match self.codec {
            Codec::Pcm => "PCM",
            Codec::Alac => "ALAC",
        };
        let kilohertz = f64::from(self.rate) / 1000.0;
        let channels = if self.channels == 1 { "mono" } else { "stereo" };
        write!(
            f,
            "{codec}, {}-bit {channels} at {kilohertz} kHz",
            self.bits
        )
    }
}

/// A sample from -1 to 1 as 16 bits, rounded, held at full.
fn to_16(sample: f32) -> i16 {
    (sample * FULL_16).round().clamp(-FULL_16, FULL_16 - 1.0) as i16
}

/// A sample from -1 to 1 as 24 bits, rounded, held at full.
fn to_24(sample: f32) -> i32 {
    (sample * FULL_24).round().clamp(-FULL_24, FULL_24 - 1.0) as i32
}

#[cfg(test)]
#[path = "tests/codec.rs"]
mod tests;
