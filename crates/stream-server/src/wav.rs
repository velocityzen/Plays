//! A WAV of a song's sound that's made as it's sent: how long it is, and
//! which sample each of its bytes is of, are known before any sound is
//! decoded, for a device that takes no sound without its length and goes
//! elsewhere in it by its bytes.

use ffmpeg::ChannelLayout;
use ffmpeg_next as ffmpeg;

use crate::media::MediaInfo;
use crate::plan::{AudioPlan, Plan};

/// The most a WAV's data takes, with room for its header: its lengths are
/// written in 32 bits.
const MOST: u64 = u32::MAX as u64 - 1024;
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
    /// What sound of `channels` at `rate`, more than 16 bits deep where
    /// `deep`, goes as in a WAV `duration` seconds long: as it is, or less
    /// where it wouldn't fit, first in its depth, then in its rate. None
    /// where even that's too long.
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
        while pcm.data(duration)? > MOST {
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

    /// Bits a second.
    pub fn bit_rate(self) -> u64 {
        u64::from(self.rate) * u64::from(self.channels) * u64::from(self.bits)
    }

    /// Bytes of a sample of every channel.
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
    /// The WAV that `plan` has the sound of `media` sent in.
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

    /// Its header: as every player reads it for 16 bits of stereo; past
    /// that, as `WAVE_FORMAT_EXTENSIBLE`, which says so where it's needed.
    pub fn header(&self) -> Vec<u8> {
        const PCM: u16 = 1;
        const EXTENSIBLE: u16 = 0xfffe;
        /// PCM as `WAVE_FORMAT_EXTENSIBLE` names it, after its number.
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

    /// Bytes in all.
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
