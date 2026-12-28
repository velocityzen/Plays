//! Sound effects in real time.
//!
//! A [`Chain`] changes the sound of one player on its way to the output. It
//! applies a gain for the loudness, night mode, the bands of the equalizer and
//! the volume, also above 100%, and a limiter keeps every sample within full
//! scale. [`Effects`] says which effects are on.
//!
//! A [`DialogueBoost`] works before that, on the way from a sound with a center
//! channel to the mix that is heard.
//!
//! A [`LoudnessMeter`] measures how loud a whole file is, and
//! [`loudness_gain`] then makes all files equally loud. [`Pauses`] finds the
//! parts without sound, so that the player can play them faster.
//!
//! The limiter looks a few milliseconds ahead, so it can turn the sound down
//! before a loud moment. The chain therefore takes a little more sound than it
//! returns, and holds it. The sound that it returns is not delayed, but
//! [`Chain::held`] frames that were already taken are still to be heard.
//!
//! The samples are interleaved: left, then right. A frame is one sample for
//! each of the channels. A [`ChainOf`] takes sound with more channels than two.
//!
//! # Real time
//!
//! A chain allocates all its memory when it is created. All other calls can
//! run on the real-time thread of an audio output.
//!
//! # Examples
//!
//! ```
//! use effects::{CHANNELS, Chain, Shape};
//!
//! /// Plays `sound` at twice its volume.
//! fn twice_as_loud(sound: &[f32], rate: u32) -> Vec<f32> {
//!     let mut chain = Chain::new(rate);
//!     let shape = Shape {
//!         volume: 2.0,
//!         ..Shape::default()
//!     };
//!     let mut heard = vec![0.0; sound.len()];
//!     let (mut fed, mut taken) = (0, 0);
//!     while taken < sound.len() {
//!         let left = (sound.len() - taken) / CHANNELS;
//!         let end = (fed + chain.wants(left) * CHANNELS).min(sound.len());
//!         if fed < end {
//!             chain.feed(&sound[fed..end], &shape);
//!             fed = end;
//!         } else {
//!             chain.finish();
//!         }
//!         taken += chain.add_into(&mut heard[taken..]) * CHANNELS;
//!     }
//!     heard
//! }
//!
//! let heard = twice_as_loud(&[0.9; 9600], 48_000);
//! assert!(heard.iter().all(|sample| (0.0..=1.0).contains(sample)));
//! ```

mod chain;
mod compressor;
mod dialogue;
mod equalizer;
mod limiter;
mod loudness;
mod pauses;
mod preset_file;
mod ramp;

use serde::{Deserialize, Serialize};

pub use chain::{Chain, ChainOf, MAX_FEED, Shape};
pub use dialogue::DialogueBoost;
pub use equalizer::{BAND_FREQUENCIES, BANDS, Bands, Equalizer, MAX_BAND_GAIN};
pub use loudness::{LoudnessMeter, loudness_gain};
pub use pauses::Pauses;
pub use preset_file::{PresetFileError, PresetFormat};

/// The number of channels of a stereo sound. The samples are interleaved: left,
/// then right.
pub const CHANNELS: usize = 2;
/// The highest volume of a player, where 1 is the volume of its file.
pub const MAX_VOLUME: f32 = 2.0;

/// The effects that are on for the sound of one player. By default, none is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// Whether loud parts are quieter, and quiet parts louder.
    pub night_mode: bool,
    /// Whether a stereo mix gets more of the center channel, where films have
    /// their dialogue.
    pub dialogue_boost: bool,
    /// Whether the sound of every file is equally loud.
    pub same_loudness: bool,
    /// The equalizer, with its bands also while it is off.
    pub equalizer: Equalizer,
    /// Whether pauses in the sound play faster.
    pub skip_silence: bool,
}

impl Effects {
    /// Returns these effects, with those of `before` in place of the ones that
    /// are off.
    pub fn or(self, before: Self) -> Self {
        Self {
            night_mode: self.night_mode || before.night_mode,
            dialogue_boost: self.dialogue_boost || before.dialogue_boost,
            same_loudness: self.same_loudness || before.same_loudness,
            equalizer: if self.equalizer.on || !before.equalizer.on {
                self.equalizer
            } else {
                before.equalizer
            },
            skip_silence: self.skip_silence || before.skip_silence,
        }
    }
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
