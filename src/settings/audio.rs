//! The settings on the Audio pane: the output, and the speakers of screens.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The values of the maximum volume that the user can set.
///
/// It does not go down to 0, because then nothing could be heard at any volume.
pub const MAX_VOLUME_RANGE: RangeInclusive<f32> = 0.1..=media::MAX_VOLUME;

/// An audio output that the user selected in Settings → Audio.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    /// The identifier of the output in the system. It stays the same after a
    /// restart.
    pub id: String,
    /// The name of the output. The app shows it while the output is not
    /// connected.
    pub name: String,
}

/// The audio output for all sound of the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioOutputSettings {
    /// The output, or `None` for the default output of the system.
    pub device: Option<AudioDevice>,
    /// Whether the app stays silent while the selected output is not
    /// connected. If it is `false`, the app uses the default output of the
    /// system during that time.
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

/// Whether a window that moves to a screen plays through the speakers of that
/// screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenSpeakers {
    /// Use the setting
    /// [`Settings::sound_follows_screen`](super::Settings::sound_follows_screen).
    #[default]
    Default,
    /// Never. The window plays through the output of the app.
    Never,
    /// Always, also if the window used another output before.
    Always,
}

#[cfg(test)]
#[path = "tests/audio.rs"]
mod tests;
