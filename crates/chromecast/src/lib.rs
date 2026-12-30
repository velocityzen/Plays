//! Plays media on Google Cast devices.
//!
//! Google Cast is the protocol of Chromecast, Google TV, Nest speakers and
//! speaker groups. There are two steps:
//!
//! 1. A [`Browser`] finds the devices on the network.
//! 2. A [`Session`] starts a player on one device, tells it to play a URL, and
//!    controls the playback. The device fetches the URL itself, so it must be
//!    able to reach the address.
//!
//! All calls block. They run on the thread of the caller, or on threads that
//! the crate starts. Sessions report what happens through a channel.
//!
//! # Device identity
//!
//! Each device creates its own certificate, so no authority can confirm it.
//! Store the [`Fingerprint`] from [`Session::identity`] after the first
//! connection, and pass it to the next one. The connection then fails if
//! another device answers in its place.
//!
//! # Examples
//!
//! ```no_run
//! use chromecast::{Device, Load, Media, Session, StreamType};
//!
//! /// Plays a video on a device that a `Browser` found.
//! fn play(device: &Device) -> chromecast::Result<()> {
//!     let (session, _events) = Session::connect(device, None)?;
//!     let media = Media {
//!         url: "http://192.168.1.20:8000/movie.mp4".into(),
//!         content_type: "video/mp4".into(),
//!         stream_type: StreamType::Buffered,
//!         title: Some("Movie".into()),
//!         song: None,
//!         cover: None,
//!         duration: None,
//!         text_tracks: Vec::new(),
//!         hls_segments: None,
//!     };
//!     session.load(&media, &Load::default())?;
//!     session.pause()?;
//!     session.stop();
//!     Ok(())
//! }
//! ```

#![forbid(unsafe_code)]

mod browser;
#[cfg(any(test, feature = "receiver"))]
mod certificate;
mod channel;
mod device;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod identity;
mod media;
mod proto;
#[cfg(any(test, feature = "receiver"))]
pub mod receiver;
mod session;
#[cfg(test)]
#[path = "tests/chromecast.rs"]
mod tests;

pub use browser::{Browser, Found};
pub use channel::Fingerprint;
pub use device::{Capabilities, Device, Record};
pub use error::{Error, Result};
pub use media::{
    Color, Edge, FontFamily, HlsSegments, IdleReason, Image, Media, MediaStatus, PlayerState, Song,
    StreamType, TextTrack, TextTrackStyle, Volume,
};
pub use network::Devices;
pub use session::{DEFAULT_MEDIA_RECEIVER, Ended, Event, Load, Session};
