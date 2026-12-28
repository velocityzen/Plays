//! The files before and after the file of a block, and whether the next file
//! plays at the end.
//!
//! These files come from the playlist if the block has one, and otherwise from
//! the folder of the file. [`Around`] keeps this state consistent:
//!
//! - A playlist stays only while it lists more than the current file.
//! - Each edit of the playlist is counted, so that the playlist window can
//!   follow the edits.
//! - The files of a folder are forgotten while the folder is listed again.
//! - A request to stay on the current file ends when another file opens.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::FutureExt as _;
use futures::future::Shared;
use gpui::prelude::*;
use gpui::{App, Task};
use media::source::media_in;
use media::{Neighbors, Source};
use serde_json::Value;

use super::playlist::{Place, Playlist};

/// The folders of files that open at the same time. Each folder is listed only
/// once for all of them.
#[derive(Default)]
pub struct Folders(HashMap<PathBuf, Shared<Task<Arc<[PathBuf]>>>>);

impl Folders {
    /// Returns a task that finds the files before and after `source` in its
    /// folder.
    ///
    /// The folder is listed in the background, because it can be on a slow
    /// network drive. A stream has no folder, so its result is empty.
    pub fn neighbors(&mut self, source: Source, cx: &App) -> Task<Neighbors> {
        let Some(folder) = source.folder() else {
            return Task::ready(Neighbors::default());
        };
        let listing = self
            .0
            .entry(folder.to_owned())
            .or_insert_with_key(|folder| {
                let folder = folder.clone();
                cx.background_spawn(async move { media_in(&folder).into() })
                    .shared()
            });
        let listing = listing.clone();
        cx.background_spawn(async move { source.neighbors_among(&listing.await) })
    }
}

/// The files before and after the file of a block.
pub struct Around {
    /// The files opened with this one, to play one after another, as
    /// Settings → Playback can have them, or put together in its
    /// playlist window: for the previous and next buttons in place of its
    /// folder's.
    playlist: Option<Playlist>,
    /// Counts the edits of its playlist, for its window to see them.
    edits: u64,
    /// Its playlist as the API lists it, and what that lists (`listing`).
    listing_made: RefCell<Option<(Listed, Arc<Value>)>>,
    /// The files before and after this one in its folder; `None` while the
    /// folder is listed.
    neighbors: Option<Neighbors>,
    /// What lists the folder: dropped, it stops.
    listing: Task<()>,
    /// Going on to the next file at the end of this one is called off, as
    /// its countdown's cross does.
    stays: bool,
}

/// What a listing of its playlist lists: its playlist as it is (`state`),
/// or, without one, the file it plays.
type Listed = ((u64, Option<Place>), Option<Source>);

/// The result of a step to the file before or after.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// The file is in the playlist, and the playlist has already moved to it.
    InPlaylist(Source),
    /// The playlist has no file in that direction.
    PastPlaylist,
    /// The file is in the folder of the current file.
    InFolder(PathBuf),
    /// The folder has no file in that direction.
    PastFolder,
    /// The folder is not listed yet.
    Listing,
}

impl Around {
    /// Creates the state for a file that opened with `playlist`, whose first
    /// entry is that file.
    ///
    /// If `playlist` has fewer than two entries, there is no playlist. The
    /// folder is not listed yet.
    pub fn new(playlist: Vec<Source>) -> Self {
        Self {
            playlist: Playlist::new(playlist),
            edits: 0,
            listing_made: RefCell::default(),
            neighbors: None,
            listing: Task::ready(()),
            stays: false,
        }
    }

    /// Creates the state for a file that plays with `playlist`, which can be at
    /// any place. The folder is not listed yet.
    pub fn with(playlist: Option<Playlist>) -> Self {
        Self {
            playlist: playlist.filter(|playlist| !playlist.is_redundant()),
            ..Self::new(Vec::new())
        }
    }

    /// Returns the playlist, or `None` if the block plays only its file.
    pub fn playlist(&self) -> Option<&Playlist> {
        self.playlist.as_ref()
    }

    /// Returns `true` if there is a playlist, and not only the current file.
    pub fn has_playlist(&self) -> bool {
        self.playlist.is_some()
    }

    /// Returns the number of edits of the playlist, and the place of the
    /// current file in it.
    ///
    /// The rows of the playlist window must be made again when this value
    /// changes.
    pub fn state(&self) -> (u64, Option<Place>) {
        (self.edits, self.playlist.as_ref().map(Playlist::place))
    }

    /// Returns the playlist as JSON for the API. Without a playlist, the JSON
    /// describes `playing`.
    ///
    /// `list` makes the JSON. It runs only after a change, because each check
    /// for events asks for this value.
    pub fn listing(&self, playing: &Source, list: impl FnOnce() -> Value) -> Arc<Value> {
        let alone = (!self.has_playlist()).then(|| playing.clone());
        let now = (self.state(), alone);
        if let Some((of, made)) = &*self.listing_made.borrow()
            && *of == now
        {
            return Arc::clone(made);
        }
        let made = Arc::new(list());
        *self.listing_made.borrow_mut() = Some((now, Arc::clone(&made)));
        made
    }

    /// Forgets the files of the folder, and keeps `listing`, the task that
    /// lists the folder again.
    ///
    /// A previous listing stops.
    pub fn list_folder(&mut self, listing: Task<()>) {
        self.neighbors = None;
        self.listing = listing;
    }

    /// Stores the files that the listing of the folder found.
    pub fn set_neighbors(&mut self, neighbors: Neighbors) {
        self.neighbors = Some(neighbors);
    }

    /// Returns the media files in the folder, sorted by name, or `None` until
    /// the folder is listed.
    pub fn folder_files(&self) -> Option<&[PathBuf]> {
        (self.neighbors.as_ref()).map(|neighbors| neighbors.all.as_slice())
    }

    /// Returns the next episode in the folder, which is the file whose name
    /// has a number that is one higher.
    ///
    /// Returns `None` if there is no such file, or until the folder is listed.
    pub fn next_episode(&self) -> Option<&Path> {
        self.neighbors.as_ref()?.next_episode.as_deref()
    }

    /// Returns `true` if there is a file before (`-1`) or after (`1`) the
    /// current file.
    ///
    /// If there is a playlist, the method looks there. Otherwise it looks in
    /// the folder, and returns `false` until the folder is listed.
    pub fn has_beside(&self, direction: i32) -> bool {
        if let Some(playlist) = &self.playlist {
            return playlist.beside(direction).is_some();
        }
        self.neighbors.as_ref().is_some_and(|neighbors| {
            if direction < 0 {
                neighbors.previous.is_some()
            } else {
                neighbors.next.is_some()
            }
        })
    }

    /// Finds the file before (`-1`) or after (`1`) the current file.
    ///
    /// If there is a playlist, the file comes from there, and the playlist
    /// moves to it. Otherwise the file comes from the folder.
    pub fn step(&mut self, direction: i32) -> Step {
        if let Some(playlist) = &mut self.playlist {
            return match playlist.step(direction) {
                Some(source) => Step::InPlaylist(source),
                None => Step::PastPlaylist,
            };
        }
        let Some(neighbors) = &self.neighbors else {
            return Step::Listing;
        };
        let neighbor = if direction < 0 {
            &neighbors.previous
        } else {
            &neighbors.next
        };
        match neighbor {
            Some(path) => Step::InFolder(path.clone()),
            None => Step::PastFolder,
        }
    }

    /// Returns the source that plays after the current file.
    ///
    /// This is the next entry of the playlist, or without a playlist the next
    /// episode in the folder.
    pub fn next(&self) -> Option<Source> {
        match &self.playlist {
            Some(playlist) => playlist.beside(1).cloned(),
            None => (self.next_episode()).map(|next| Source::File(next.to_owned())),
        }
    }

    /// Moves to the source that plays after the current file, and returns it.
    ///
    /// The source is the same as for [`next`](Self::next). A playlist moves to
    /// it.
    pub fn play_on(&mut self) -> Option<Source> {
        match &mut self.playlist {
            Some(playlist) => playlist.step(1),
            None => self.next(),
        }
    }

    /// Tells the playlist that `source` plays now.
    ///
    /// If the playlist contains `source`, it continues from there. Otherwise
    /// the playlist ends.
    pub fn go_to(&mut self, source: &Source) {
        if (self.playlist.as_mut()).is_some_and(|playlist| !playlist.go_to(source)) {
            self.playlist = None;
        }
    }

    /// Ends the playlist, even if it contains the file that plays next.
    pub fn end_playlist(&mut self) {
        self.playlist = None;
    }

    /// Changes the playlist with `edit`, and returns the result of `edit`.
    ///
    /// If there is no playlist, `edit` gets a new one that lists only
    /// `playing`. The playlist stays only if it lists more than the current
    /// file afterward. Each call counts as an edit.
    pub fn edit<T>(&mut self, playing: &Source, edit: impl FnOnce(&mut Playlist) -> T) -> T {
        let mut playlist =
            (self.playlist.take()).unwrap_or_else(|| Playlist::playing(vec![playing.clone()], 0));
        let edited = edit(&mut playlist);
        self.playlist = (!playlist.is_redundant()).then_some(playlist);
        self.edits += 1;
        edited
    }

    /// Returns the entries of the playlist, or only `playing` if there is no
    /// playlist.
    pub fn sources_or(&self, playing: &Source) -> Vec<Source> {
        match &self.playlist {
            Some(playlist) => playlist.sources().to_vec(),
            None => vec![playing.clone()],
        }
    }

    /// Returns `true` if playback stops at the end of this file and does not
    /// go on to the next one.
    pub fn stays(&self) -> bool {
        self.stays
    }

    /// Makes playback stop at the end of this file. The next file does not
    /// play.
    pub fn stay(&mut self) {
        self.stays = true;
    }

    /// Tells the state that another file opened. Playback goes on to the next
    /// file again.
    pub fn reset_stay(&mut self) {
        self.stays = false;
    }
}

#[cfg(test)]
#[path = "tests/around_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/around.rs"]
mod tests;
