//! Sound outputs of the app.
//!
//! - `audio` is the audio engine. It sends the sound of the app, of a block or
//!   of a window to a device.
//! - `speakers` finds AirPlay speakers and plays through them.
//!   `speaker_formats` keeps the audio format that worked on each speaker.
//! - `bluetooth` finds Bluetooth devices that are paired with the computer but
//!   not connected.
//! - `outputs` builds the list of outputs that menus and Settings show.

#[allow(clippy::module_inception)]
mod audio;
mod bluetooth;
pub mod outputs;
mod speaker_formats;
mod speakers;
#[cfg(test)]
#[path = "tests/windowless.rs"]
mod windowless;

pub use audio::{AudioEngine, OutputLease, Route, Windows};
#[cfg(test)]
pub(crate) use audio::{Bluetooth, Devices, Local, hooks::BRINGING};
#[cfg(test)]
pub(crate) use bluetooth::Paired;
#[cfg(test)]
pub(crate) use speakers::Speakers;
pub use speakers::{Held, airplay_id, forget_receiver, hold_receiver, output_kind};
