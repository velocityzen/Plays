//! The header and the length of a WAV file that the server makes while it
//! sends it.
//!
//! The server knows the length of the file, and the sample at each byte,
//! before it decodes any sound. A device that needs a length can thus play the
//! sound, and can seek with byte ranges.

use ffmpeg::ChannelLayout;
use ffmpeg_next as ffmpeg;

use crate::media::MediaInfo;
use crate::plan::{AudioPlan, Plan};

/// The most a WAV's data takes, with room for its header: its lengths are
/// written in 32 bits.
const MAX_DATA: u64 = u32::MAX as u64 - 1024;
/// The sample rates every player of WAV takes.
const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// The rate of sound at another.
const USUAL_RATE: u32 = 48_000;

/// PCM as a WAV holds it, its samples little-endian.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Pcm {
    pub channels: u16,
    pub rate: u32,
    /// Of each sample, 16 or 24.
    pub bits: u16,
}

impl Pcm {
    /// Returns the best PCM format for a WAV file of a duration in seconds.
    ///
    /// `deep` tells if the source has more than 16 bits for each sample. A WAV
    /// file cannot be larger than 4 GiB. If the sound is too long, the
    /// function first reduces the bits, and then the sample rate. Returns
    /// `None` if the sound is still too long, or if the duration is not valid.
    pub fn fitting(channels: u16, rate: u32, deep: bool, duration: f64) -> Option<Self> {
        let mut rate = rate;
        while rate > RATES[RATES.len() - 1] && rate.is_multiple_of(2) {
            rate /= 2;
        }
        let mut pcm = Self {
            channels: channels.max(1),
            rate: if RATES.contains(&rate) {
                rate
            } else {
                USUAL_RATE
            },
            bits: if deep { 24 } else { 16 },
        };
        while pcm.data(duration)? > MAX_DATA {
            if pcm.bits > 16 {
                pcm.bits = 16;
            } else if RATES.contains(&(pcm.rate / 2)) {
                pcm.rate /= 2;
            } else {
                return None;
            }
        }
        Some(pcm)
    }

    /// Returns the bit rate in bits per second.
    pub fn bit_rate(self) -> u64 {
        u64::from(self.rate) * u64::from(self.channels) * u64::from(self.bits)
    }

    /// Returns the number of bytes for one sample of all channels.
    pub fn block(self) -> u64 {
        u64::from(self.channels) * u64::from(self.bits / 8)
    }

    /// Bytes `duration` seconds take: an even number, as a WAV's data has.
    fn data(self, duration: f64) -> Option<u64> {
        if !duration.is_finite() || duration <= 0.0 {
            return None;
        }
        // Far past the most, as a number that large converts to the largest.
        let samples = (duration * f64::from(self.rate)).ceil() as u64;
        samples
            .checked_next_multiple_of(2)?
            .checked_mul(self.block())
    }
}

/// A WAV of a media's sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Wav {
    pub pcm: Pcm,
    /// Bytes of sound.
    data: u64,
}

impl Wav {
    /// Returns the WAV file for the sound of a plan.
    ///
    /// Returns `None` if the plan does not re-encode the sound, or if the
    /// duration is not known.
    pub fn of(plan: &Plan, media: &MediaInfo) -> Option<Self> {
        let Some(AudioPlan::Encode {
            channels,
            sample_rate,
            bit_rate,
            ..
        }) = plan.audio
        else {
            return None;
        };
        let samples = u64::from(channels) * u64::from(sample_rate);
        let pcm = Pcm {
            channels,
            rate: sample_rate,
            bits: u16::try_from(bit_rate.checked_div(samples)?).ok()?,
        };
        Some(Self {
            pcm,
            data: pcm.data(media.duration?)?,
        })
    }

    /// Returns the header of the file.
    ///
    /// Sound with more than 16 bits or more than two channels gets the
    /// `WAVE_FORMAT_EXTENSIBLE` header, which such sound needs.
    pub fn header(&self) -> Vec<u8> {
        const PCM: u16 = 1;
        const EXTENSIBLE: u16 = 0xfffe;
        /// The last 14 bytes of the format ID for PCM in a
        /// `WAVE_FORMAT_EXTENSIBLE` header.
        const SUBTYPE: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
        let Pcm {
            channels,
            rate,
            bits,
        } = self.pcm;
        let extensible = bits > 16 || channels > 2;
        let mut format = Vec::new();
        let kind = if extensible { EXTENSIBLE } else { PCM };
        format.extend(kind.to_le_bytes());
        format.extend(channels.to_le_bytes());
        format.extend(rate.to_le_bytes());
        format.extend(((self.pcm.bit_rate() / 8) as u32).to_le_bytes());
        format.extend((self.pcm.block() as u16).to_le_bytes());
        format.extend(bits.to_le_bytes());
        if extensible {
            format.extend(22u16.to_le_bytes());
            format.extend(bits.to_le_bytes());
            format.extend(speakers(channels).to_le_bytes());
            format.extend(PCM.to_le_bytes());
            format.extend(SUBTYPE);
        }
        let length = |bytes: u64| (bytes as u32).to_le_bytes();
        let chunks = 4 + 8 + format.len() as u64 + 8 + self.data;
        let mut header = b"RIFF".to_vec();
        header.extend(length(chunks));
        header.extend(b"WAVEfmt ");
        header.extend(length(format.len() as u64));
        header.extend(format);
        header.extend(b"data");
        header.extend(length(self.data));
        header
    }

    /// Returns the length of the file in bytes, with its header.
    pub fn len(&self) -> u64 {
        self.header().len() as u64 + self.data
    }
}

/// Which speakers each of `channels` is for, as they're decoded and
/// encoded: a bit each, as FFmpeg and `WAVE_FORMAT_EXTENSIBLE` both have
/// them.
fn speakers(channels: u16) -> u32 {
    let speakers = ChannelLayout::default(i32::from(channels)).bits();
    u32::try_from(speakers).unwrap_or(0)
}

#[cfg(test)]
#[path = "tests/wav_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/wav.rs"]
mod tests;
