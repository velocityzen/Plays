//! Casts media from one copy of Plays to another.
//!
//! One copy is the receiver and the other copy is the sender:
//!
//! - The [`Receiver`] accepts connections. It passes each request to the
//!   application, which plays the media and answers. The application announces
//!   the receiver on the network with an [`advert`], which lists its
//!   [`Capabilities`].
//! - A [`Browser`] finds the receivers on the network. The sender uses
//!   [`pair`] once, with the PIN that the receiver shows. Then a [`Sender`]
//!   tells the receiver what to play, and controls the playback.
//!
//! The connection is encrypted with keys from the pairing. The application
//! holds the state of a pairing ([`Core`]), and the receiver reaches it through
//! a [`Keeper`].
//!
//! This crate does not play media itself. All calls block. They run on the
//! thread of the caller, or on threads that the crate starts. Both sides
//! report what happens through channels.

#![forbid(unsafe_code)]

mod browser;
mod capabilities;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod message;
mod receiver;
mod sender;
mod setup;
mod wire;

pub use browser::{Browser, Found, Peer, SERVICE, advert, id_of};
pub use capabilities::{Capabilities, Codec, Hdr, MAX_CHANNELS, MAX_PIXELS};
pub use error::{Error, Result};
pub use message::{
    Changes, Command, Cover, Event, Load, Loudness, MAX_CAST, PROTOCOL, Pick, State, Status,
    Subtitles, cast_id, takes_class,
};
pub use network::Devices;
pub use pairing::{Controller, Identity, Paired};
pub use receiver::{Asked, Connection, Incoming, Receiver, Senders, Tells};
pub use sender::{Pairing, Sender, forget, pair};
pub use setup::{Core, Keeper, MAX_WRONG_PINS};
pub use wire::MAX_LINE;

/// Restores the identity of a receiver from its stored `secret`.
///
/// The id of the identity comes from the public key. See [`id_of`]. To get the
/// secret for storage, call [`Identity::secret`].
pub fn identity(secret: [u8; 32]) -> Identity {
    let public = Identity::from_secret("", secret).public();
    Identity::from_secret(id_of(&public), secret)
}

#[cfg(test)]
#[path = "tests/peers.rs"]
mod tests;
