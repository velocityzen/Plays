//! Plays media on AirPlay receivers.
//!
//! A receiver is a TV, a set-top box or a speaker that accepts media from
//! other devices. This crate finds receivers on the network, pairs with them,
//! and sends media to them:
//!
//! 1. A [`Browser`] finds receivers. Each one is a [`Device`].
//! 2. [`Device::pairing`] tells how a receiver lets a sender in. If it needs a
//!    PIN or a password, use [`PinPairing`] or [`PasswordPairing`] once, and
//!    keep the [`Credentials`].
//! 3. A [`VideoSession`] tells a TV to play a URL. The TV fetches the URL
//!    itself, so it must be able to reach the address. An [`AudioStream`]
//!    sends live sound to a speaker.
//!
//! All calls block. They run on the thread of the caller, or on threads that
//! the crate starts. A session reports what the receiver does through a
//! channel of [`Event`]s.
//!
//! There are two versions of the protocol, and this crate supports both.
//! AirPlay 2 receivers use an encrypted session. AirPlay 1 receivers are
//! older, and many of them have no encryption.
//!
//! With the `receiver` feature, this crate can also be a receiver that other
//! devices play to. See the `receiver` module.
//!
//! # Examples
//!
//! ```no_run
//! use airplay::{Credentials, Device, Sender, VideoSession};
//!
//! /// Plays a video on a TV that a `Browser` found.
//! fn play(tv: &Device, credentials: &Credentials) -> airplay::Result<()> {
//!     let sender = Sender::new("My computer");
//!     let (mut session, _events) = VideoSession::connect(tv, Some(credentials), &sender)?;
//!     session.play("http://192.168.1.20:8000/movie.mp4", 0.0, None, true)?;
//!     session.seek(90.0)?;
//!     session.stop();
//!     Ok(())
//! }
//! ```

#![forbid(unsafe_code)]

mod alac;
mod audio;
mod browser;
mod channel;
mod codec;
mod connection;
mod credentials;
mod crypto;
mod device;
mod digest;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod message;
mod now_playing;
mod property_list;
mod ptp;
#[cfg(any(test, feature = "receiver"))]
pub mod receiver;
mod remote;
mod rsa;
mod rtp;
mod screen;
mod session;
#[cfg(test)]
#[path = "tests/airplay.rs"]
mod tests;
mod video;

pub use audio::{AudioStream, Follower};
pub use browser::{Browser, Found};
pub use codec::{Codec, Encoder, Encoders, Format, Sound};
pub use credentials::Credentials;
pub use device::{Device, Features, Leaves, Pairing, Record, Shows};
pub use error::{Error, Result};
pub use network::Devices;
pub use network::clock::Clock;
pub use now_playing::{Artwork, NowPlaying, Progress};
pub use ptp::Ptp;
pub use remote::{Command, Remote, Streams, StreamsKeeper};
pub use screen::{Hdr, Screen};
pub use session::{Event, Sender};
pub use video::{PasswordPairing, PinPairing, PlaybackInfo, PlaybackState, VideoSession};
