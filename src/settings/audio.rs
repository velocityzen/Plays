//! The settings on the Audio pane: the output, and the speakers of screens.

use serde::{Deserialize, Serialize};

/// An audio output picked in Settings → Audio.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    /// What the system knows it by, from run to run.
    pub id: String,
    /// What it is called, to show while it isn't connected.
    pub name: String,
}

/// Which audio output everything plays through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioOutputSettings {
    /// `None` for the system's default output, whichever it is.
    pub device: Option<AudioDevice>,
    /// While the device picked isn't connected, play through nothing until
    /// it is, rather than the system's default.
    pub wait_for_device: bool,
}

impl Default for AudioOutputSettings {
    fn default() -> Self {
        Self {
            device: None,
            wait_for_device: true,
        }
    }
}

/// Whether a window moved to a screen plays through its speakers
/// (`Settings::screen_speakers`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenSpeakers {
    /// As `Settings::sound_follows_screen` says.
    #[default]
    Default,
    /// Never: it plays as the app does there.
    Never,
    /// Always, whatever it played through.
    Always,
}

#[cfg(test)]
#[path = "tests/audio.rs"]
mod tests;
