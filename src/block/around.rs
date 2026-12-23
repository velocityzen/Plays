//! What plays before and after a block's file: its playlist, if it has
//! one, else the media files in its folder; and whether it goes on to the
//! next at its end. Only these methods change them: its playlist is kept
//! only while it says more than the file alone, each edit of it is
//! counted for its playlist window, its folder is forgotten while it's
//! listed again, and going on, called off, is called off for one file.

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

/// The folders of files that open at once, each listed once for them all.
#[derive(Default)]
pub struct Folders(HashMap<PathBuf, Shared<Task<Arc<[PathBuf]>>>>);

impl Folders {
    /// The files before and after `source` in its folder, once that's
    /// listed, in the background: it may be on a network drive.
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

/// Where a step to the file before or after goes.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// To this one in its playlist, which plays it now.
    InPlaylist(Source),
    /// Nowhere: its playlist has none there.
    PastPlaylist,
    /// To this file in its folder.
    InFolder(PathBuf),
    /// Nowhere: its folder has none there.
    PastFolder,
    /// Nowhere yet: its folder is still listed.
    Listing,
}

impl Around {
    /// Around a file opened with `playlist`, the first of which it is: none
    /// for fewer than two. Its folder isn't listed yet.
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

    pub fn playlist(&self) -> Option<&Playlist> {
        self.playlist.as_ref()
    }

    /// Whether it has a playlist, not just the file it plays.
    pub fn has_playlist(&self) -> bool {
        self.playlist.is_some()
    }

    /// What its playlist window's rows change with: each edit of its
    /// playlist, and where the one playing is in it.
    pub fn state(&self) -> (u64, Option<Place>) {
        (self.edits, self.playlist.as_ref().map(Playlist::place))
    }

    /// Its playlist as `list` lists it for the API, or `playing`, the one it
    /// plays, without one: listed again only once it changes, as each look
    /// for events asks.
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

    /// Its file's folder is listed again, by `listing`: what it knew of it
    /// is forgotten till it's listed, and a listing before stops.
    pub fn list_folder(&mut self, listing: Task<()>) {
        self.neighbors = None;
        self.listing = listing;
    }

    /// Its file's folder, as listed.
    pub fn listed(&mut self, neighbors: Neighbors) {
        self.neighbors = Some(neighbors);
    }

    /// The media files in its file's folder, by name, once listed.
    pub fn folder_files(&self) -> Option<&[PathBuf]> {
        (self.neighbors.as_ref()).map(|neighbors| neighbors.all.as_slice())
    }

    /// The file in its folder numbered one more than its own, where there's
    /// one, once listed (`Neighbors::next_episode`).
    pub fn next_episode(&self) -> Option<&Path> {
        self.neighbors.as_ref()?.next_episode.as_deref()
    }

    /// There's a file before (`-1`) or after (`1`) the one playing: in its
    /// playlist, if it has one, else in its folder, once listed.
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

    /// Step to the file before (`-1`) or after (`1`) the one playing: in
    /// its playlist, if it has one, which plays it from now on, else in its
    /// folder.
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

    /// What plays after the one playing: the next in its playlist, if it has
    /// one, else its next episode in its folder.
    pub fn next(&self) -> Option<Source> {
        match &self.playlist {
            Some(playlist) => playlist.beside(1).cloned(),
            None => (self.next_episode()).map(|next| Source::File(next.to_owned())),
        }
    }

    /// Play on from the one playing to what plays after it (`next`): in its
    /// playlist, it plays that from now on.
    pub fn play_on(&mut self) -> Option<Source> {
        match &mut self.playlist {
            Some(playlist) => playlist.step(1),
            None => self.next(),
        }
    }

    /// `source` plays from now on: in its playlist, it goes on from there;
    /// not, its playlist ends.
    pub fn go_to(&mut self, source: &Source) {
        if (self.playlist.as_mut()).is_some_and(|playlist| !playlist.go_to(source)) {
            self.playlist = None;
        }
    }

    /// Its playlist ends, even where it has the file that plays from now
    /// on, which plays alone.
    pub fn end_playlist(&mut self) {
        self.playlist = None;
    }

    /// Change its playlist by `edit`, a list of `playing`, the one it
    /// plays, where it has none, and keep it only while it says more than
    /// that; what `edit` hands back. Counted, as an edit.
    pub fn edit<T>(&mut self, playing: &Source, edit: impl FnOnce(&mut Playlist) -> T) -> T {
        let mut playlist =
            (self.playlist.take()).unwrap_or_else(|| Playlist::playing(vec![playing.clone()], 0));
        let edited = edit(&mut playlist);
        self.playlist = (!playlist.says_nothing()).then_some(playlist);
        self.edits += 1;
        edited
    }

    /// Its playlist's files, or `playing`, the one it plays, without one.
    pub fn sources_or(&self, playing: &Source) -> Vec<Source> {
        match &self.playlist {
            Some(playlist) => playlist.sources().to_vec(),
            None => vec![playing.clone()],
        }
    }

    /// Whether going on to the next file at the end of this one is called
    /// off.
    pub fn stays(&self) -> bool {
        self.stays
    }

    /// Call off going on to the next file at the end of this one.
    pub fn stay(&mut self) {
        self.stays = true;
    }

    /// Another file opened in place of the one playing: going on is no
    /// longer called off.
    pub fn opened(&mut self) {
        self.stays = false;
    }
}

#[cfg(test)]
#[path = "tests/around_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/around.rs"]
mod tests;
