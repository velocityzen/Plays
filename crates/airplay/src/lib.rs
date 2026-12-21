//! AirPlay receivers: found on the network, paired with, and sent to. A TV
//! plays a URL it's given and is driven while it does; a speaker takes
//! live sound. Everything blocks, on the caller's thread or the session's
//! own; what a session says as it goes comes over a channel.

#![forbid(unsafe_code)]

mod alac;
mod audio;
mod browser;
mod channel;
mod codec;
mod connection;
mod crypto;
mod device;
mod digest;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod hex;
mod message;
mod pairing;
mod property_list;
mod ptp;
#[cfg(any(test, feature = "receiver"))]
pub mod receiver;
mod rsa;
mod rtp;
mod screen;
mod session;
mod srp;
#[cfg(test)]
#[path = "tests/airplay.rs"]
mod tests;
mod tlv8;
mod video;

pub use audio::AudioStream;
pub use browser::{Browser, Found};
pub use codec::{Codec, Encoder, Encoders, Format, Sound};
pub use device::{Device, Features, Pairing, Record};
pub use error::{Error, Result};
pub use network::clock::Clock;
pub use pairing::Credentials;
pub use ptp::Ptp;
pub use screen::{Hdr, Screen};
pub use session::{Event, Sender};
pub use video::{PasswordPairing, PinPairing, PlaybackInfo, PlaybackState, VideoSession};
