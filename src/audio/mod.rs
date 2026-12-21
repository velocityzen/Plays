//! Where sound plays: the audio engine (`audio`), routing the app's, each
//! block's and each window's output to a device; AirPlay speakers
//! (`speakers`), with the formats they played in (`speaker_formats`), and
//! Bluetooth devices paired but not connected (`bluetooth`) among them;
//! and the outputs as menus and Settings list them (`outputs`).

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
