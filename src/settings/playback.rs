//! The settings on the Playback pane for several files and for the time under
//! the seek bar.

use serde::{Deserialize, Serialize};

/// The content of the time display under the seek bar of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeShown {
    pub precision: TimePrecision,
    pub duration: TimeDuration,
    /// Whether the display contains the time of day at which the file ends.
    /// The calculation uses the current playback speed.
    pub ends: bool,
}

/// The precision of the time display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimePrecision {
    /// Whole seconds, such as `1:23`.
    #[default]
    Seconds,
    /// Milliseconds, such as `1:23.456`.
    Milliseconds,
    /// Frames as a timecode, such as `0:01:23:12`. The hours always show. A
    /// file without video shows milliseconds.
    Frames,
}

/// The second time in the time display, after the position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeDuration {
    #[default]
    Total,
    Left,
}

/// What happens when the user opens several files or a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeveralFiles {
    /// Each file opens in its own block, and all of them play.
    #[default]
    Together,
    /// All files open in one block, which plays them one after another.
    Playlist,
    /// Each file opens in its own window, and all of them play.
    Windows,
}
