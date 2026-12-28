//! The equalizer of a block, the presets, and the names of the bands.
//!
//! [`BlockEqualizer`] says whether a block has the equalizer of Settings or one
//! of its own. [`presets`] lists the presets that Plays comes with, and those of the user,
//! which [`OwnPresets`] keeps in files.

mod block_equalizer;
mod own_presets;
mod presets;

pub use block_equalizer::BlockEqualizer;
pub use own_presets::{OwnPresets, read_preset};
pub use presets::{BAND_NAMES, Preset, gain_label, own_name, preset, preset_of, presets};
