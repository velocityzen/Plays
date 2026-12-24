//! Other copies of Plays on the network. One that receives advertises
//! itself over mDNS as `_plays._tcp`, with what its hardware plays
//! (`Capabilities`); others find it (`Browser`), pair with the PIN it
//! shows (`pair`), and have it play a URL, which they drive while it does
//! (`Sender`), over a channel that pairing encrypts. The receiving side
//! (`Receiver`) hands what it's asked to the app, which answers. Nothing
//! here knows how the media plays. Everything blocks, on the caller's
//! thread or a connection's own; what each side hears comes over a
//! channel.

#![forbid(unsafe_code)]

mod browser;
mod capabilities;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod message;
mod receiver;
mod sender;
mod wire;

pub use browser::{Browser, Found, Peer, SERVICE, advert, id_of};
pub use capabilities::{Capabilities, Codec, Hdr, MOST_CHANNELS, MOST_PIXELS};
pub use error::{Error, Result};
pub use message::{
    Changes, Command, Cover, Event, Load, MOST_CAST, PROTOCOL, Pick, State, Status, Subtitles,
    cast_id, takes_class,
};
pub use pairing::{Controller, Identity, Paired};
pub use receiver::{Asked, Connection, Incoming, Receiver, Tells};
pub use sender::{Pairing, Sender, forget, pair};
pub use wire::MOST_LINE;

/// The identity a receiving Plays keeps, from the seed of its key
/// (`Identity::secret`): its id is `id_of` its public key, as its advert
/// says.
pub fn identity(secret: [u8; 32]) -> Identity {
    let public = Identity::from_secret("", secret).public();
    Identity::from_secret(id_of(&public), secret)
}

#[cfg(test)]
#[path = "tests/peers.rs"]
mod tests;
