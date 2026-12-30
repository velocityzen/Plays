//! Plays music on the outputs of a Roon Server.
//!
//! Roon is a music system for the home. Its server knows the audio devices in
//! the house, which it calls outputs, and groups them into zones. This crate
//! connects to the server as an extension, which is Roon's name for a program
//! that adds a feature to it.
//!
//! There are three steps:
//!
//! 1. A [`Browser`] finds the servers on the network.
//! 2. A [`Client`] connects to one server and lists its zones. The user must
//!    enable the extension once, in the settings of Roon.
//! 3. A [`Session`] plays URLs on one zone. The server fetches each URL
//!    itself, so it must be able to reach the address.
//!
//! All calls block. They run on the thread of the caller, or on threads that
//! the crate starts. Browsers and sessions report what happens through
//! channels.
//!
//! Roon can play its own music on the same zones. For this reason, a session
//! controls a zone only while a track of that session plays there.
//!
//! # Examples
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use roon::{Client, Extension, Media, Server};
//!
//! /// Plays a song on the first zone of a server that a `Browser` found.
//! fn play(server: Server) -> roon::Result<()> {
//!     let extension = Extension {
//!         id: "com.example.player".into(),
//!         name: "Example Player".into(),
//!         version: "1.0.0".into(),
//!         publisher: "Example".into(),
//!     };
//!     // Store the token, so that the user enables the extension only once.
//!     let keep = |token: &str| println!("token: {token}");
//!     let changed = || println!("the zones changed");
//!     let client = Client::start(server, extension, None, keep, changed)?;
//!     client.wait_until_enabled(Duration::from_secs(120))?;
//!
//!     let zone = &client.zones()[0];
//!     let (session, _events) = client.start_session(&zone.id)?;
//!     let song = Media {
//!         url: "http://192.168.1.20:8000/song.flac".into(),
//!         title: "Song".into(),
//!         artist: None,
//!         album: None,
//!         cover: None,
//!     };
//!     session.play(&song, 0.0)?;
//!     // Dropping the session ends it, so keep it while the song plays.
//!     std::thread::park();
//!     Ok(())
//! }
//! ```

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
pub use network::Devices;
/// The clock that browsers and clients use to measure time. A test can use a
/// clock that it moves forward itself.
pub use network::clock::Clock;
pub use session::{Ended, Event, Media, Session, State, Status, Track};
pub use sood::Server;
pub use zones::{Output, Scale, Volume, Zone};
