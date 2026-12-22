//! UPnP media renderers, as DLNA has them: smart TVs and speakers found on
//! the network, told to play a URL, then driven while they do. Everything
//! blocks, on the caller's thread or a session's own; what a browser finds
//! and what a session says as it goes come over channels. A renderer to
//! play to is in `receiver`, behind that feature.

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
/// What a session or a browser is timed by: the system's, or one a test
/// steps.
pub use network::clock::Clock;
pub use session::{Ended, Event, Session};
pub use soap::Fault;
