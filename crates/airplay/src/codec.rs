//! How a speaker's sound is coded: its codec, PCM, ALAC (lossless in
//! about half the bytes), AAC-LC or AAC-ELD (lossy, in a tenth), its
//! rate, its depth and its channels. AirPlay 1 names a codec by `cn` in the
//! speaker's record and by the ANNOUNCE's `rtpmap` and `fmtp`, and takes
//! stereo at 44.1 kHz alone. AirPlay 2 names a format by a bit of the
//! stream SETUP's `audioFormat`, and its codec by `ct`; a speaker lists
//! the formats it takes as such bits in `GET /info`. The crate codes PCM
//! and ALAC itself; AAC, its caller codes (`Encoder`).

use std::borrow::Cow;
use std::fmt;

use plist::{Dictionary, Value};

use crate::alac;
use crate::rtp::FRAMES_PER_PACKET;

/// `cn`'s numbers for them.
const CN_PCM: u8 = 0;
const CN_ALAC: u8 = 1;
const CN_AAC_LC: u8 = 2;
const CN_AAC_ELD: u8 = 3;
/// Frames in each packet of AAC-LC and of AAC-ELD, as AirPlay sends them.
const LC_FRAMES: usize = 1024;
const ELD_FRAMES: usize = 480;
/// The rates AAC's configs index.
const AAC_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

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
    /// AAC's low-complexity profile: each packet one raw frame of 1024.
    AacLc,
    /// AAC's enhanced low-delay profile, as mirroring sends sound: each
    /// packet one raw frame of 480, without SBR.
    AacEld,
}

impl Codec {
    fn name(self) -> &'static str {
        match self {
            Self::Pcm => "PCM",
            Self::Alac => "ALAC",
            Self::AacLc => "AAC-LC",
            Self::AacEld => "AAC-ELD",
        }
    }
}

/// Codes a speaker's sound in a format the crate doesn't code itself.
pub trait Encoder: Send {
    /// A packet: `Format::frames` frames, interleaved in the format's
    /// channels, from -1 to 1. Its bytes, or why it couldn't.
    fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>, String>;

    /// Frames it holds back: how much later than its frames a packet's
    /// sound is heard.
    fn delay(&self) -> u32;
}

/// What makes an encoder for a format the crate doesn't code itself: none
/// where it can't, and the format isn't sent.
pub type Encoders<'a> = &'a dyn Fn(Format) -> Option<Box<dyn Encoder>>;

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

/// The SSRCs that name the formats of buffered packets, as Apple's
/// senders write them and Shairport Sync reads them.
const BUFFERED_SSRCS: [(u32, &str); 4] = [
    (0x1200_0000, "ALAC/44100/16/2"),
    (0x1500_0000, "ALAC/48000/24/2"),
    (0x1600_0000, "AAC-LC/44100/16/2"),
    (0x1700_0000, "AAC-LC/48000/16/2"),
];

/// ALAC in stereo.
const fn alac(rate: u32, bits: u8, bit: u8) -> Format {
    Format {
        codec: Codec::Alac,
        rate,
        bits,
        channels: 2,
        bit,
    }
}

/// AAC-ELD, coded from 16 bits' worth.
const fn eld(rate: u32, channels: u8, bit: u8) -> Format {
    Format {
        codec: Codec::AacEld,
        rate,
        bits: 16,
        channels,
        bit,
    }
}

/// AAC-LC in stereo, coded from 16 bits' worth.
const fn lc(rate: u32, bit: u8) -> Format {
    Format {
        codec: Codec::AacLc,
        rate,
        bits: 16,
        channels: 2,
        bit,
    }
}

impl Format {
    /// ALAC, 16-bit stereo at 44.1 kHz: what every speaker that takes
    /// ALAC takes.
    pub const ALAC: Self = alac(44_100, 16, 18);
    /// PCM, 16-bit stereo at 44.1 kHz: what every speaker takes.
    pub const PCM: Self = pcm(44_100, 16, 2, 11);
    /// AAC-LC and AAC-ELD, stereo at 44.1 kHz: what AirPlay 1 takes of
    /// them.
    pub const AAC_LC: Self = lc(44_100, 22);
    pub const AAC_ELD: Self = eld(44_100, 2, 24);

    /// Every format Plays sends, the best first: stereo at 44.1 kHz and
    /// up, lossless then lossy; mono at those rates, lossless then lossy;
    /// then the lower rates, stereo before mono at each, as losing the
    /// highs is worse than losing the stereo. Of the lossless, the deeper
    /// and the faster first, ALAC before PCM of the same; of the lossy,
    /// AAC-LC before AAC-ELD, which gives up some of its sound for less
    /// delay.
    pub const ALL: [Self; 28] = [
        alac(48_000, 24, 21),
        pcm(48_000, 24, 2, 17),
        alac(44_100, 24, 19),
        pcm(44_100, 24, 2, 13),
        alac(48_000, 16, 20),
        pcm(48_000, 16, 2, 15),
        Self::ALAC,
        Self::PCM,
        lc(48_000, 23),
        Self::AAC_LC,
        eld(48_000, 2, 25),
        Self::AAC_ELD,
        pcm(48_000, 24, 1, 16),
        pcm(44_100, 24, 1, 12),
        pcm(48_000, 16, 1, 14),
        pcm(44_100, 16, 1, 10),
        eld(48_000, 1, 32),
        eld(44_100, 1, 31),
        pcm(32_000, 16, 2, 9),
        pcm(32_000, 16, 1, 8),
        pcm(24_000, 16, 2, 7),
        pcm(24_000, 16, 1, 6),
        eld(24_000, 1, 27),
        pcm(16_000, 16, 2, 5),
        pcm(16_000, 16, 1, 4),
        eld(16_000, 1, 26),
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

    /// Bits a sample: coded from, for a lossy codec.
    pub fn bits(self) -> u8 {
        self.bits
    }

    pub fn channels(self) -> u8 {
        self.channels
    }

    /// Frames in each packet: the stream SETUP's `spf`.
    pub fn frames(self) -> usize {
        match self.codec {
            Codec::Pcm | Codec::Alac => FRAMES_PER_PACKET,
            Codec::AacLc => LC_FRAMES,
            Codec::AacEld => ELD_FRAMES,
        }
    }

    /// Whether the crate codes it itself, without an `Encoder`.
    pub(crate) fn coded_here(self) -> bool {
        matches!(self.codec, Codec::Pcm | Codec::Alac)
    }

    /// The AudioSpecificConfig of AAC that receivers decode by: they
    /// aren't sent one, so a sender's must be this. AAC-LC's frames are
    /// 1024; AAC-ELD's 480, without SBR or the resilience tools. None for
    /// other codecs, and rates AAC doesn't index.
    pub fn audio_specific_config(self) -> Option<Vec<u8>> {
        let index = AAC_RATES.iter().position(|&rate| rate == self.rate)? as u32;
        let channels = u32::from(self.channels);
        match self.codec {
            // Object type 2, AAC LC; the rate's index; the channels; 1024
            // frames, no core coder, no extension.
            Codec::AacLc => {
                let bits = (2 << 11) | (index << 7) | (channels << 3);
                Some((bits as u16).to_be_bytes().to_vec())
            }
            // 31 then 7: object type 39, ER AAC ELD. Then the rate's
            // index, the channels, 480 frames; no resilience tools, no
            // SBR, no extensions; and the error protection, none.
            Codec::AacEld => {
                let bits = (31 << 27) | (7 << 21) | (index << 17) | (channels << 13) | (1 << 12);
                Some(bits.to_be_bytes().to_vec())
            }
            Codec::Pcm | Codec::Alac => None,
        }
    }

    /// The next format down in `ALL`, if any.
    pub fn below(self) -> Option<Self> {
        let at = Self::ALL.iter().position(|format| *format == self)?;
        Self::ALL.get(at + 1).copied()
    }

    /// What it's kept as: such as `PCM/48000/24/2`.
    pub fn name(self) -> String {
        let codec = self.codec.name();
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
    /// or lists none, as a speaker found only on `_airplay._tcp` does;
    /// AAC-LC and AAC-ELD where it takes them. None where it takes none of
    /// them.
    pub fn for_codecs(codecs: &[u8]) -> Vec<Self> {
        let mut formats = Vec::new();
        if codecs.contains(&CN_ALAC) {
            formats.push(Self::ALAC);
        }
        if codecs.is_empty() || codecs.contains(&CN_PCM) {
            formats.push(Self::PCM);
        }
        if codecs.contains(&CN_AAC_LC) {
            formats.push(Self::AAC_LC);
        }
        if codecs.contains(&CN_AAC_ELD) {
            formats.push(Self::AAC_ELD);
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

    /// The formats a speaker's `GET /info` says it takes as buffered
    /// sound, the best first: `supportedFormats`' `bufferStream`, of those
    /// a buffered packet can name. None where it doesn't say.
    pub fn buffered_in(info: &Dictionary) -> Option<Vec<Self>> {
        let formats = info
            .get("supportedFormats")?
            .as_dictionary()?
            .get("bufferStream")?
            .as_unsigned_integer()?;
        let mut formats = Self::among(formats);
        formats.retain(|format| format.buffered_ssrc().is_some());
        Some(formats)
    }

    /// What a buffered packet's SSRC says it is in, as Apple's senders
    /// say it: a receiver decodes it by that, and drops a packet whose
    /// SSRC names nothing. None for a format no SSRC names, which goes in
    /// realtime alone.
    pub(crate) fn buffered_ssrc(self) -> Option<u32> {
        BUFFERED_SSRCS
            .iter()
            .find(|(_, name)| *name == self.name())
            .map(|&(ssrc, _)| ssrc)
    }

    /// The format a buffered packet's SSRC names.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_buffered_ssrc(ssrc: u32) -> Option<Self> {
        let (_, name) = BUFFERED_SSRCS.iter().find(|(named, _)| *named == ssrc)?;
        Self::named(name)
    }

    /// AirPlay 2's compression type, `ct`.
    pub(crate) fn compression_type(self) -> u64 {
        match self.codec {
            Codec::Pcm => 1,
            Codec::Alac => 2,
            Codec::AacLc => 4,
            Codec::AacEld => 8,
        }
    }

    /// Its bit in AirPlay 2's `audioFormat`, as `GET /info` lists it.
    pub fn audio_format(self) -> u64 {
        1 << self.bit
    }

    /// What the ANNOUNCE's `rtpmap` and `fmtp` say of it, after the
    /// payload type, for the formats AirPlay 1 takes: AAC-LC with nothing
    /// in its `fmtp`, as iOS announces it.
    pub(crate) fn sdp(self) -> Option<(&'static str, &'static str)> {
        // ALAC's parameters: frames, version, bits, the history's
        // multiplier, start and limit, channels, the longest run, the most
        // bytes and the bit rate unsaid, and the rate. PCM is sent them too.
        let alac = "352 0 16 40 10 14 2 255 0 0 44100";
        match self {
            Self::PCM => Some(("L16/44100/2", alac)),
            Self::ALAC => Some(("AppleLossless", alac)),
            Self::AAC_LC => Some(("mpeg4-generic/44100/2", "")),
            Self::AAC_ELD => Some((
                "mpeg4-generic/44100/2",
                "mode=AAC-eld; constantDuration=480",
            )),
            _ => None,
        }
    }

    /// Interleaved stereo in its channels: mixed to mono for a mono
    /// format.
    pub(crate) fn channelled(self, samples: &[f32]) -> Cow<'_, [f32]> {
        if self.channels == 1 {
            samples
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[left, right]| (left + right) / 2.0)
                .collect()
        } else {
            Cow::Borrowed(samples)
        }
    }

    /// A packet's frames, interleaved in its channels from -1 to 1, coded
    /// here: rounded to its depth, louder held at full. Nothing for a
    /// codec coded elsewhere.
    pub(crate) fn encode(self, samples: &[f32]) -> Vec<u8> {
        match (self.codec, self.bits) {
            (Codec::AacLc | Codec::AacEld, _) => Vec::new(),
            (Codec::Alac, 24) => {
                let samples: Vec<i32> = samples.iter().map(|&sample| to_24(sample)).collect();
                alac::encode_24(&samples)
            }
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
    /// isn't what this codes, and none at all for a codec coded
    /// elsewhere, which its frame alone is kept of.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn decode(self, payload: &[u8]) -> Option<Vec<f32>> {
        match (self.codec, self.bits) {
            (Codec::AacLc | Codec::AacEld, _) => Some(Vec::new()),
            (Codec::Alac, 24) => Some(
                alac::decode_24(payload)?
                    .into_iter()
                    .map(|sample| sample as f32 / FULL_24)
                    .collect(),
            ),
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

    /// The 44.1 kHz stereo format of AirPlay 2's `ct`, for a SETUP
    /// without `audioFormat`.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_compression_type(ct: u64) -> Option<Self> {
        [Self::PCM, Self::ALAC, Self::AAC_LC, Self::AAC_ELD]
            .into_iter()
            .find(|format| format.compression_type() == ct)
    }

    /// The format an ANNOUNCE's SDP names by its `rtpmap` and, where two
    /// share one, its `fmtp`: AAC-ELD's mode, or else AAC-LC.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn from_sdp(sdp: &str) -> Option<Self> {
        let attribute = |name: &str| {
            sdp.lines().find_map(|line| {
                let value = line.strip_prefix("a=")?.strip_prefix(name)?;
                let value = value.strip_prefix(':')?.trim();
                // After the payload type.
                Some(value.split_once(' ').map_or("", |(_, rest)| rest))
            })
        };
        let (rtpmap, fmtp) = (attribute("rtpmap")?, attribute("fmtp").unwrap_or_default());
        let eld = Self::AAC_ELD.sdp().map(|(_, parameters)| parameters);
        [Self::PCM, Self::ALAC, Self::AAC_LC, Self::AAC_ELD]
            .into_iter()
            .find(|format| {
                format.sdp().is_some_and(|(name, _)| name == rtpmap)
                    && match format.codec {
                        Codec::AacLc => !fmtp.contains("AAC-eld"),
                        Codec::AacEld => Some(fmtp) == eld,
                        Codec::Pcm | Codec::Alac => true,
                    }
            })
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let codec = self.codec.name();
        let kilohertz = f64::from(self.rate) / 1000.0;
        let channels = if self.channels == 1 { "mono" } else { "stereo" };
        if self.coded_here() {
            let bits = self.bits;
            write!(f, "{codec}, {bits}-bit {channels} at {kilohertz} kHz")
        } else {
            write!(f, "{codec}, {channels} at {kilohertz} kHz")
        }
    }
}

/// How a speaker's sound goes: in a format, buffered or in realtime. Each
/// format of `Format::ALL` goes buffered first, where the speaker takes
/// it so: over TCP, sent ahead, and timed by the speaker's PTP clock, it
/// rides out more of the network. Then in realtime.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Sound {
    pub format: Format,
    pub buffered: bool,
}

impl Sound {
    /// Suffixed to a buffered one's name.
    const BUFFERED: &str = "/buffered";

    pub fn realtime(format: Format) -> Self {
        Self {
            format,
            buffered: false,
        }
    }

    pub fn buffered(format: Format) -> Self {
        Self {
            format,
            buffered: true,
        }
    }

    /// Where it ranks among those Plays sends, the best first: none of a
    /// format it doesn't send.
    pub(crate) fn rank(self) -> Option<usize> {
        let at = Format::ALL.iter().position(|known| *known == self.format)?;
        Some(2 * at + usize::from(!self.buffered))
    }

    /// The next one down: buffered, the format in realtime; in realtime,
    /// the next format down, buffered. None from the last.
    pub fn below(self) -> Option<Self> {
        if self.buffered {
            return Some(Self::realtime(self.format));
        }
        self.format.below().map(Self::buffered)
    }

    /// What it's kept as: the format's name, such as `PCM/48000/24/2`,
    /// with `/buffered` after it if it is.
    pub fn name(self) -> String {
        let name = self.format.name();
        if self.buffered {
            name + Self::BUFFERED
        } else {
            name
        }
    }

    /// The one kept as `name`, if Plays sends it.
    pub fn named(name: &str) -> Option<Self> {
        match name.strip_suffix(Self::BUFFERED) {
            Some(format) => Format::named(format).map(Self::buffered),
            None => Format::named(name).map(Self::realtime),
        }
    }
}

impl fmt::Display for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.format)?;
        if self.buffered {
            write!(f, ", buffered")?;
        }
        Ok(())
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
