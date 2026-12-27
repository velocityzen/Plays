//! The settings on the Playback pane for the rows of a playlist.

use serde::{Deserialize, Serialize};

/// The text of each row in a playlist window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistRows {
    pub format: RowFormat,
    /// The pattern for [`RowFormat::Custom`]. See
    /// [`Pattern`](crate::pattern::Pattern).
    pub pattern: String,
}

/// The content of a row, which comes from the tags of the file. If there is no
/// title, the row shows the name of the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowFormat {
    FileName,
    Title,
    #[default]
    TitleArtist,
    TitleArtistAlbum,
    /// The text from [`PlaylistRows::pattern`].
    Custom,
}

impl Default for PlaylistRows {
    fn default() -> Self {
        Self {
            format: RowFormat::default(),
            pattern: "{disc}.{track} {artist} – {title}".to_owned(),
        }
    }
}

impl PlaylistRows {
    /// Returns the pattern for the selected format.
    pub fn pattern(&self) -> &str {
        match self.format {
            RowFormat::FileName => "{file}",
            RowFormat::Title => "{title}",
            RowFormat::TitleArtist => "{title}  {artist}",
            RowFormat::TitleArtistAlbum => "{title}  {artist} · {album}",
            RowFormat::Custom => &self.pattern,
        }
    }
}

#[cfg(test)]
#[path = "tests/playlist.rs"]
mod tests;
