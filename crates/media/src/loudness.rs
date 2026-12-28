//! The loudness of the sound of a file, from its tags or measured.
//!
//! Many music files state it in tags, as ReplayGain or as EBU R 128. For any
//! other file, [`measure`] finds it. A player with the effect
//! [`Effects::same_loudness`](crate::Effects::same_loudness) uses it to play
//! all files equally loud.
//!
//! A loudness is in LUFS (loudness units relative to full scale). It is below
//! 0, and most music is from -16 to -7.

use std::ffi::CStr;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
pub use effects::loudness_gain;
use effects::{CHANNELS, LoudnessMeter};
use ffmpeg_next::ChannelLayout;
use ffmpeg_next::format::context::Input;
use serde::{Deserialize, Serialize};

use crate::listening::Listening;
use crate::tracks::{Track, TrackKind};

/// What each kind of tag brings a file to, in LUFS.
const REPLAY_GAIN: f32 = -18.0;
const R128: f32 = -23.0;
/// The loudness a file can have, in LUFS. One a tag says is outside of it is
/// wrong.
const POSSIBLE: std::ops::RangeInclusive<f32> = -70.0..=10.0;

/// The longest sound measured as a whole, in seconds. Of a longer one, parts
/// of this length are, this many of them, spread evenly.
const WHOLE: f64 = 15.0 * 60.0;
const PARTS: u32 = 60;
const PART: f64 = 3.0;

/// The loudness that the tags of a file or a stream state, which `tag` reads
/// by name: that of R 128, as Opus has it, or else that of ReplayGain.
pub(crate) fn tagged(tag: impl Fn(&CStr) -> Option<String>) -> Option<f32> {
    let r128 = || {
        // In 256ths of a decibel.
        let gain: i32 = tag(c"R128_TRACK_GAIN")?.parse().ok()?;
        Some(R128 - gain as f32 / 256.0)
    };
    let replay_gain = || {
        // "-6.54 dB", or without the unit.
        let gain = tag(c"REPLAYGAIN_TRACK_GAIN")?.to_ascii_lowercase();
        let gain: f32 = gain.trim_end_matches("db").trim_end().parse().ok()?;
        Some(REPLAY_GAIN - gain)
    };
    let possible = |loudness: &f32| POSSIBLE.contains(loudness);
    r128()
        .filter(possible)
        .or_else(|| replay_gain().filter(possible))
}

/// Gives the only audio track of `tracks` the loudness that the tags of the
/// file `input` state, if its stream's own tags state none: most music files
/// have their tags so. With several, no one can say which it's of.
pub(crate) fn tag_only_track(input: &Input, tracks: &mut [Track]) {
    let mut sounds = tracks
        .iter_mut()
        .filter(|track| track.kind == TrackKind::Audio);
    if let (Some(only), None) = (sounds.next(), sounds.next())
        && only.loudness.is_none()
    {
        only.loudness = tagged(|key| ffmpeg_safe::tag(&input.metadata(), key));
    }
}

/// The loudness of one track of a file, from [`measure`].
///
/// Store it, and use it when the file opens again
/// ([`Wanted::measured`](crate::picking::Wanted::measured)).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    /// The index of the audio track.
    pub track: usize,
    /// The loudness in LUFS.
    pub loudness: f32,
}

/// Measures the loudness of an audio stream in LUFS, as EBU R 128 does.
///
/// `stream` is the index of the stream in the file at `path`. The sound is
/// measured as it plays in stereo. Sound of more than 15 minutes is measured
/// in 60 short parts from start to end.
///
/// Returns `None` if there is only silence.
///
/// This decodes a lot of sound. Do not call it on the UI thread. Set `stop` to
/// `true` from another thread to end the call early.
///
/// # Errors
///
/// Returns an error if the file cannot be read, if the stream is not audio, or
/// if its sound cannot be decoded. Also returns an error after `stop` is set.
pub fn measure(path: &Path, stream: usize, stop: &AtomicBool) -> Result<Option<f32>> {
    let mut listening = Listening::open(path, stream, ChannelLayout::STEREO, None)?;
    let mut meter = LoudnessMeter::new(listening.rate());
    match listening.duration() {
        Some(duration) if duration > WHOLE => {
            let part = (PART * f64::from(listening.rate())) as usize;
            for index in 0..PARTS {
                listening.seek(duration * (f64::from(index) + 0.5) / f64::from(PARTS))?;
                meter.skip();
                let mut heard = 0;
                listening.hear(stop, |_, sound| {
                    meter.feed(sound);
                    heard += sound.len() / CHANNELS;
                    if heard < part {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                })?;
            }
        }
        _ => {
            listening.hear(stop, |_, sound| {
                meter.feed(sound);
                ControlFlow::Continue(())
            })?;
        }
    }
    Ok(meter.loudness())
}

#[cfg(test)]
#[path = "tests/loudness.rs"]
mod tests;
