//! The settings on the Playback pane: what several files do, and what
//! the time under a seek bar shows.

use serde::{Deserialize, Serialize};

/// How the time under a block's seek bar shows: how precisely, what it
/// shows after where the file is, and when the file ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeShown {
    pub precision: TimePrecision,
    pub duration: TimeDuration,
    /// The time of day the file ends, at the speed it plays.
    pub ends: bool,
}

/// How precisely the time under a seek bar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimePrecision {
    /// Whole seconds: `1:23`.
    #[default]
    Seconds,
    /// `1:23.456`.
    Milliseconds,
    /// A video's frames, as timecode, its hours always: `0:01:23:12`.
    /// Sound, which has none, shows milliseconds.
    Frames,
}

/// What the time under a seek bar shows after where the file is: how long
/// it is, or how long is left of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeDuration {
    #[default]
    Total,
    Left,
}

/// What several files opened at once, or a folder's, do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeveralFiles {
    /// Each opens in a block of its own, all playing.
    #[default]
    Together,
    /// They open in one block, which plays them one after another.
    Playlist,
    /// Each opens in a window of its own, all playing.
    Windows,
}
