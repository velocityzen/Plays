//! Changes to the playlist of a block, for the playlist window and the
//! `block.playlist` commands.
//!
//! They select a file to play, move, add and remove files, and save the
//! playlist as a file. If a block has no playlist, its list contains only the
//! current file. When files are added to it, it becomes a playlist.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use gpui::{AppContext as _, Context, PathPromptOptions, Task};
use serde_json::Value;

use super::Block;
use crate::api::commands::playlist::listed;
use crate::block::playlist::{Place, Playlist};
use crate::files;
use crate::player_window::expanded;
use crate::recents;
use media::{Source, Tags, playlist_file};

/// A row of the playlist window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistRow {
    /// The place in the playlist, which starts at 1.
    pub number: usize,
    pub source: Source,
    /// Whether this is the file that the block plays now.
    pub current: bool,
}

/// What the rows of a block's playlist window change with.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::block) struct PlaylistState {
    /// How many times its playlist was edited.
    edits: u64,
    /// Where the one playing is in it, and which that is.
    place: Option<Place>,
    playing: Source,
    /// Whether that one is opened, so that it's known what it says.
    known: bool,
}

impl Block {
    /// Returns the rows of the playlist window, in order.
    ///
    /// If the current file was removed from the playlist, no row is for it.
    /// Without a playlist, there is one row for the current file.
    pub fn playlist_rows(&self) -> Vec<PlaylistRow> {
        let current = self.playback.local().source();
        let Some(playlist) = self.around.playlist() else {
            return vec![PlaylistRow {
                number: 1,
                source: current.clone(),
                current: true,
            }];
        };
        let place = playlist.place();
        (playlist.sources().iter().enumerate())
            .map(|(at, source)| PlaylistRow {
                number: at + 1,
                source: source.clone(),
                current: place == Place::In(at),
            })
            .collect()
    }

    /// Returns the playlist as JSON for the command `block.playlist.ls`.
    ///
    /// The JSON is made again only if the playlist changed.
    pub fn playlist_listed(&self) -> Arc<Value> {
        let playing = self.playback.local().source();
        (self.around).listing(playing, || listed(&self.playlist_rows()))
    }

    /// Returns the number of files in the playlist. Without a playlist, this
    /// is 1.
    pub fn playlist_len(&self) -> usize {
        (self.around.playlist()).map_or(1, |playlist| playlist.sources().len())
    }

    /// Returns the files at the places `numbers`, which start at 1.
    ///
    /// Without a playlist, only place 1 is valid, and it is the current file.
    /// Returns `None` if one of the places is not valid.
    pub fn playlist_files(&self, numbers: &[usize]) -> Option<Vec<Source>> {
        let sources = self.playlist_sources();
        (numbers.iter())
            .map(|number| {
                number
                    .checked_sub(1)
                    .and_then(|at| sources.get(at))
                    .cloned()
            })
            .collect()
    }

    /// Returns `true` if the block has a playlist, and not only its current
    /// file.
    pub fn has_playlist(&self) -> bool {
        self.around.has_playlist()
    }

    /// What its playlist window's rows change with.
    pub(in crate::block) fn playlist_state(&self) -> PlaylistState {
        let (edits, place) = self.around.state();
        let player = self.playback.local();
        PlaylistState {
            edits,
            place,
            playing: player.source().clone(),
            known: player.is_known(),
        }
    }

    /// What the file it plays says in its tags, once it's opened.
    pub(in crate::block) fn playing_tags(&self) -> Option<Tags> {
        let info = self.playback.local().info()?;
        Some(self.tags(&info))
    }

    /// What it would save as a playlist: its playlist, or the one it
    /// plays.
    fn playlist_sources(&self) -> Vec<Source> {
        self.around.sources_or(self.playback.local().source())
    }

    /// Change its playlist by `edit`, a list of the one it plays where it
    /// has none, and keep it only while it says more than that; what
    /// `edit` hands back. What's opened ahead to run into is looked at
    /// again, as the next may be another now.
    fn edit_playlist<T>(
        &mut self,
        edit: impl FnOnce(&mut Playlist) -> T,
        cx: &mut Context<Self>,
    ) -> T {
        let playing = self.playback.local().source().clone();
        let edited = self.around.edit(&playing, edit);
        self.open_next(cx);
        cx.notify();
        edited
    }

    /// Plays the file at the place `number`, which starts at 1.
    ///
    /// If the block already plays this file, nothing changes. The new file
    /// plays if the current file plays, or if Settings start files
    /// automatically. Returns `false` if there is no such place.
    pub fn play_in_playlist(&mut self, number: usize, cx: &mut Context<Self>) -> bool {
        let Some(at) = number.checked_sub(1) else {
            return false;
        };
        let picked = self.edit_playlist(
            |playlist| match playlist.place() {
                Place::In(playing) if playing == at => Some(None),
                _ => playlist.play(at).map(Some),
            },
            cx,
        );
        if let Some(Some(source)) = &picked {
            let playing = self.is_playing();
            self.switch_to(source.clone(), playing, cx);
        }
        picked.is_some()
    }

    /// Moves the files at the places `from` together to the place `to`. Places
    /// start at 1.
    ///
    /// The files keep their order, and the first of them is at `to` afterward.
    /// Returns `false`, and moves nothing, if `from` is empty, if a place is
    /// not valid, or if there is not enough room after `to`.
    pub fn move_in_playlist(&mut self, from: &[usize], to: usize, cx: &mut Context<Self>) -> bool {
        let (Some(from), Some(to)) = (places(from), to.checked_sub(1)) else {
            return false;
        };
        self.edit_playlist(|playlist| playlist.move_to(&from, to), cx)
    }

    /// Removes the files at the places `numbers`, which start at 1.
    ///
    /// If the current file is one of them, it continues to play, and then the
    /// playlist starts from its first file. Returns `false`, and removes
    /// nothing, if `numbers` is empty or if a place is not valid.
    pub fn remove_from_playlist(&mut self, numbers: &[usize], cx: &mut Context<Self>) -> bool {
        let Some(at) = places(numbers) else {
            return false;
        };
        self.edit_playlist(|playlist| playlist.remove(&at), cx)
    }

    /// Adds `sources` to the playlist at the place `at`, which starts at 1, or
    /// at the end if `at` is `None`.
    ///
    /// A folder adds the media files in it, and a playlist file adds its
    /// entries. They are found in the background, because they can be on a
    /// slow network drive. The returned task ends when the files are added.
    pub fn add_to_playlist(
        &mut self,
        sources: Vec<Source>,
        at: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let listing = cx.background_spawn(async move { expanded(sources) });
        cx.spawn(async move |this, cx| {
            let sources = listing.await;
            this.update(cx, |block, cx| block.insert_in_playlist(at, sources, cx))
                .ok();
        })
    }

    /// Put `sources` in its playlist at `at`, from 1, or after the rest.
    fn insert_in_playlist(
        &mut self,
        at: Option<usize>,
        sources: Vec<Source>,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            self.note("Nothing to add to its playlist", cx);
            return;
        }
        let at = at.map_or(usize::MAX, |number| number.saturating_sub(1));
        self.edit_playlist(|playlist| playlist.insert(at, sources), cx);
    }

    /// Asks the user for files and folders, and adds them as
    /// [`add_to_playlist`](Self::add_to_playlist) does.
    pub fn ask_to_add_to_playlist(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let sources = paths.into_iter().map(Source::File).collect();
                this.update(cx, |block, cx| block.add_to_playlist(sources, at, cx))?
                    .await;
            }
            anyhow::Ok(())
        })
        .detach();
    }

    /// Saves the playlist, or the current file if there is no playlist, as a
    /// playlist file at `path`.
    ///
    /// The file is written in the background, and a note shows the result. A
    /// saved playlist is added to the recent files. The returned task ends
    /// when this is done.
    pub fn save_playlist(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        let sources = self.playlist_sources();
        let saving = path.clone();
        let saved = cx.background_spawn(async move {
            let folder = saving.parent().unwrap_or(Path::new("/"));
            let text = playlist_file::to_m3u(&sources, folder);
            files::write_theirs(&saving, text.as_bytes())
                .with_context(|| format!("{}", saving.display()))
        });
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            this.update(cx, |block, cx| match saved {
                Ok(()) => {
                    recents::note_source(&Source::File(path), cx);
                    block.note_change("Saved its playlist", cx);
                }
                Err(err) => {
                    log::warn!("could not save the playlist: {err:#}");
                    block.note(format!("Can't save its playlist: {err:#}"), cx);
                }
            })
            .ok();
        })
    }

    /// Asks the user where to save the playlist, and saves it as
    /// [`save_playlist`](Self::save_playlist) does.
    ///
    /// The dialog starts in the folder of the current file. For a stream, it
    /// starts in the home folder.
    pub fn ask_to_save_playlist(&mut self, cx: &mut Context<Self>) {
        let folder = match self.playback.local().source() {
            Source::File(path) => path.parent().map(Path::to_owned),
            Source::Url(_) => None,
        };
        let folder = folder.or_else(dirs::home_dir).unwrap_or_else(|| "/".into());
        let path = cx.prompt_for_new_path(&folder, Some("Playlist.m3u8"));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = path.await {
                this.update(cx, |block, cx| block.save_playlist(path, cx))?
                    .await;
            }
            anyhow::Ok(())
        })
        .detach();
    }
}

/// `numbers`, places from 1, as places from 0: none if one is 0.
fn places(numbers: &[usize]) -> Option<Vec<usize>> {
    numbers.iter().map(|number| number.checked_sub(1)).collect()
}

#[cfg(test)]
#[path = "tests/playlist_editing.rs"]
mod tests;
