//! The languages files open in, set on the Audio and Subtitles panes.

use serde::{Deserialize, Serialize};

/// The languages to play a file's audio and show its subtitles in, first
/// first, each by its code (`tracks::language`): a file opens with the
/// first it has. None leaves it to the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Languages {
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
}
