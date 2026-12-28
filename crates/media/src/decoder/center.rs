//! The center channel in the stereo mix of a sound, for the dialogue boost.
//!
//! Films have most of their dialogue there. The mixer gets only the stereo
//! mix, so the boost happens here, where the channel is still its own.

use anyhow::Result;
use effects::DialogueBoost;
use ffmpeg::format::Sample;
use ffmpeg::{ChannelLayout, Dictionary, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Layout, Resampler, only_channel};

use super::audio::{flushed, resampled};

pub(super) struct Center {
    /// Which of the channels it is.
    channel: usize,
    /// As the one that mixes all the channels down, so what this one makes
    /// of the center alone is its share of that mix, sample for sample.
    resampler: Resampler,
    boost: DialogueBoost,
}

impl Center {
    /// The center of sound in the layout and rate of `input`, to be mixed
    /// down to `output`; none if it has none.
    pub(super) fn new(
        input: (Sample, Layout, u32),
        output: (Sample, ChannelLayout, u32),
    ) -> Result<Option<Self>> {
        let Some(channel) = input.1.center() else {
            return Ok(None);
        };
        Ok(Some(Self {
            channel,
            boost: DialogueBoost::new(output.2, usize::from(output.1.channels() as u16)),
            resampler: Resampler::new(input, output, Dictionary::new())?,
        }))
    }

    /// Add more of the center of `frame` to `mix`, which it was mixed down
    /// to, if the boost is `on`: whether there's more of it in `mix`.
    pub(super) fn boost(
        &mut self,
        frame: &frame::Audio,
        mix: &mut [f32],
        on: bool,
    ) -> Result<bool> {
        self.boost.turn(on);
        // Changing the rate, it holds sound back, so it hears all of it.
        if self.boost.is_off() && self.resampler.input().2 == self.resampler.output_rate() {
            return Ok(false);
        }
        let center = only_channel(frame, self.channel)?;
        let center = resampled(&mut self.resampler, &center)?;
        Ok(self.add(mix, &center))
    }

    /// As `boost`, for the last of the sound, which the resampler held back.
    pub(super) fn finish(&mut self, mix: &mut [f32]) -> Result<bool> {
        let center = flushed(&mut self.resampler)?;
        Ok(self.add(mix, &center))
    }

    fn add(&mut self, mix: &mut [f32], center: &[f32]) -> bool {
        if self.boost.is_off() {
            return false;
        }
        self.boost.add(mix, center);
        true
    }
}

#[cfg(test)]
#[path = "tests/center.rs"]
mod tests;
