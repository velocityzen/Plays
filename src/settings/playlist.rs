//! The settings of a playlist's rows, on the Playback pane: what each says
//! of its file.

use serde::{Deserialize, Serialize};

/// What each row of a playlist's window says of its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistRows {
    pub format: RowFormat,
    /// What `RowFormat::Custom` says, as `pattern::Pattern` reads it.
    pub pattern: String,
}

/// What a row says of its file, by its tags: its name, where they have no
/// title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowFormat {
    FileName,
    Title,
    #[default]
    TitleArtist,
    TitleArtistAlbum,
    /// What `PlaylistRows::pattern` says.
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
    /// The pattern a row's line is made by.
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
