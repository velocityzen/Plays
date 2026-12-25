//! The settings on the Music pane: how a sound file's block looks.

use serde::{Deserialize, Serialize};

/// How an audio file's block looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicMode {
    /// What plays behind its cover.
    pub visualizer: Visualizer,
    /// Its codec, bits, sample rate, channels and bit rate, under its tags.
    pub show_quality: bool,
    /// A blur of its cover's colors fills the block behind it, where it
    /// has a cover.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visualizer {
    None,
    /// A speaker whose cone moves with the level.
    Speaker,
    /// A line across the bottom, in the cover's colors, that moves with the
    /// sound's pitches.
    Wave,
}
