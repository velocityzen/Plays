//! Plays media on UPnP and DLNA devices.
//!
//! UPnP is a set of protocols for devices in a home network. DLNA adds rules
//! for media, and most smart TVs and many speakers follow them. A device that
//! plays media is called a renderer. There are two steps:
//!
//! 1. A [`Browser`] finds the renderers on the network.
//! 2. A [`Session`] tells one renderer to play a URL, and controls the
//!    playback. The renderer fetches the URL itself, so it must be able to
//!    reach the address.
//!
//! All calls block. They run on the thread of the caller, or on threads that
//! the crate starts. Browsers and sessions report what happens through
//! channels.
//!
//! With the `receiver` feature, this crate can also be a renderer that other
//! programs play to. See the `receiver` module.
//!
//! # What the media server must send
//!
//! TVs are strict about the HTTP headers of the media. Your server must answer
//! with these headers:
//!
//! - `transferMode.dlna.org`: `Streaming`, or the mode that the renderer asks
//!   for.
//! - `contentFeatures.dlna.org`: the same value as [`Media::features`]. For a
//!   file that supports byte ranges, it contains `DLNA.ORG_OP=01`. For a
//!   stream that is created during playback, it contains `DLNA.ORG_OP=10` and
//!   `DLNA.ORG_CI=1`. In both cases, it also contains `DLNA.ORG_FLAGS`.
//! - `TimeSeekRange.dlna.org`: the time range of the response, if the request
//!   has this header. The response must start at the time that the renderer
//!   asks for.
//! - `CaptionInfo.sec`: the address of the subtitles, if the request has the
//!   header `getcaptionInfo.sec: 1`. Samsung TVs ask for this before playback.
//!
//! # Examples
//!
//! ```no_run
//! use dlna::{Device, Kind, Media, Session};
//!
//! /// Plays a video on a renderer that a `Browser` found.
//! fn play(device: &Device) -> dlna::Result<()> {
//!     let (session, _events) = Session::connect(device)?;
//!     let media = Media {
//!         url: "http://192.168.1.20:8000/movie.mp4".into(),
//!         mime: "video/mp4".into(),
//!         features: None,
//!         kind: Kind::Video,
//!         title: Some("Movie".into()),
//!         artist: None,
//!         album: None,
//!         album_artist: None,
//!         cover: None,
//!         duration: None,
//!         size: None,
//!         subtitles: None,
//!     };
//!     session.load(&media)?;
//!     session.play()?;
//!     session.stop();
//!     Ok(())
//! }
//! ```

#![forbid(unsafe_code)]

#[cfg(any(test, feature = "receiver"))]
mod announce;
mod browser;
mod device;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod http;
mod media;
#[cfg(any(test, feature = "receiver"))]
pub mod receiver;
#[cfg(any(test, feature = "receiver"))]
mod services;
mod session;
mod soap;
mod ssdp;
#[cfg(test)]
mod testing;
#[cfg(test)]
#[path = "tests/dlna.rs"]
mod tests;
mod xml;

pub use browser::{Browser, Found};
pub use device::{Device, Icon, Service};
pub use error::{Error, Result};
#[cfg(any(test, feature = "receiver"))]
pub use media::Described;
pub use media::{
    Capability, Kind, Media, Picture, Position, Status, Subtitles, TransportState, Volume, sought,
};
pub use network::Devices;
/// The clock that browsers and sessions use to measure time. A test can use a
/// clock that it moves forward itself.
pub use network::clock::Clock;
pub use session::{Ended, Event, Session};
pub use soap::Fault;
