//! Sound effects for stereo sound, in real time.
//!
//! A [`Chain`] changes the sound of one player on its way to the output. It
//! applies the volume, also above 100%, and a limiter keeps every sample
//! within full scale.
//!
//! The limiter looks a few milliseconds ahead, so it can turn the sound down
//! before a loud moment. The chain therefore takes a little more sound than it
//! returns, and holds it. The sound that it returns is not delayed, but
//! [`Chain::held`] frames that were already taken are still to be heard.
//!
//! The samples are interleaved: left, then right. A frame is one sample for
//! each of the two channels.
//!
//! # Real time
//!
//! A chain allocates all its memory when it is created. All other calls can
//! run on the real-time thread of an audio output.
//!
//! # Examples
//!
//! ```
//! use effects::{CHANNELS, Chain};
//!
//! /// Plays `sound` at twice its volume.
//! fn twice_as_loud(sound: &[f32], rate: u32) -> Vec<f32> {
//!     let mut chain = Chain::new(rate);
//!     let mut heard = vec![0.0; sound.len()];
//!     let (mut fed, mut taken) = (0, 0);
//!     while taken < sound.len() {
//!         let left = (sound.len() - taken) / CHANNELS;
//!         let end = (fed + chain.wants(left) * CHANNELS).min(sound.len());
//!         if fed < end {
//!             chain.feed(&sound[fed..end], 2.0);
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
mod limiter;
mod ramp;

pub use chain::{Chain, MAX_FEED};

/// The number of channels of the sound. The samples are interleaved: left,
/// then right.
pub const CHANNELS: usize = 2;
/// The highest volume of a player, where 1 is the volume of its file.
pub const MAX_VOLUME: f32 = 2.0;
