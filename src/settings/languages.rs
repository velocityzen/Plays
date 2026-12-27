//! The preferred languages for sound and subtitles, from the Audio and
//! Subtitles panes.

use serde::{Deserialize, Serialize};

/// The preferred languages for sound and for subtitles, as language codes.
///
/// The most preferred language comes first. A file opens with the first
/// language that it contains. If a list is empty, the file decides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Languages {
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
}
