//! Playing on a Roon Server's outputs. A server is found on the network
//! (`Browser`); connected to as an extension (`Client`), which the user
//! enables once in Roon, it says which zones it has, and takes sessions
//! that play a URL on one (`Session`), which the server fetches. Everything
//! blocks, on the caller's thread or the crate's own; what a browser finds
//! and what a session says as it goes come over channels.
//!
//! Roon plays music of its own on the same zones, so what a session does
//! to a zone, it does only while its own track plays there.

#![forbid(unsafe_code)]

mod browser;
mod channel;
mod client;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod moo;
mod session;
mod sood;
#[cfg(test)]
#[path = "tests/roon.rs"]
mod tests;
mod websocket;
mod zones;

pub use browser::{Browser, Found};
pub use client::{Client, Extension, Standing};
pub use error::{Error, Result};
/// What a client or a browser is timed by: the system's, or one a test
/// steps.
pub use network::clock::Clock;
pub use session::{Ended, Event, Media, Session, State, Status, Track};
pub use sood::Server;
pub use zones::{Output, Scale, Volume, Zone};
