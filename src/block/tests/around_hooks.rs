//! What a test sets and reads of what plays around a block's file.

use super::{Around, Playlist};

impl Around {
    /// Its file's folder has been listed.
    pub fn knows_folder(&self) -> bool {
        self.neighbors.is_some()
    }

    /// Play through `playlist` as it is, at the file it's at.
    pub fn set_playlist_as(&mut self, playlist: Option<Playlist>) {
        self.playlist = playlist;
    }

    /// `playlist` in place of its own, as an edit of it.
    pub fn replace_playlist(&mut self, playlist: Option<Playlist>) {
        self.playlist = playlist;
        self.edits += 1;
    }
}
