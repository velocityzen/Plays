//! The equalizer of a block, the presets, and the names of the bands.
//!
//! [`BlockEqualizer`] says whether a block has the equalizer of Settings or one
//! of its own. [`Presets`] keeps each [`Preset`] in a file, also those that
//! Plays comes with.

mod block_equalizer;
mod preset;
mod presets;

pub use block_equalizer::BlockEqualizer;
pub use preset::{BAND_NAMES, Preset, gain_label, valid_name};
pub use presets::{Presets, read_preset};
