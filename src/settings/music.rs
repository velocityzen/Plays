//! The settings on the Music pane: the look of a block that plays a sound
//! file.

use serde::{Deserialize, Serialize};

/// The look of a block that plays a sound file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicMode {
    /// The animation behind the cover.
    pub visualizer: Visualizer,
    /// Whether the block shows the codec, the bit depth, the sample rate, the
    /// channels and the bit rate.
    pub show_quality: bool,
    /// Whether a blurred copy of the cover fills the block. This has no effect
    /// if there is no cover.
    pub cover_background: bool,
}

impl Default for MusicMode {
    fn default() -> Self {
        Self {
            visualizer: Visualizer::Speaker,
            show_quality: true,
            cover_background: true,
        }
    }
}

/// An animation that moves with the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visualizer {
    None,
    /// A speaker that moves with the level of the sound.
    Speaker,
    /// A line at the bottom that moves with the frequencies of the sound. It
    /// has the colors of the cover.
    Wave,
}
