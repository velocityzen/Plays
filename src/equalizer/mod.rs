//! The presets of the equalizer, and the names of its bands.
//!
//! [`presets`] lists the presets that Plays comes with, and those of the user,
//! which [`OwnPresets`] keeps in files.

mod own_presets;
mod presets;

pub use own_presets::{OwnPresets, read_preset};
pub use presets::{BAND_NAMES, Preset, gain_label, own_name, preset, preset_of, presets};
