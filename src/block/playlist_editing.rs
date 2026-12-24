//! A block's playlist as its playlist window shows it and the
//! `block.playlist` commands change it: what it lists, the file playing
//! among them, one picked to play, moved, added or taken out, and the
//! whole saved as a playlist file. Without a playlist, a block lists the
//! file it plays, and files added to it make one.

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

/// A row of a block's playlist, as its window lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistRow {
    /// Its place in the playlist, from 1.
    pub number: usize,
    pub source: Source,
    /// It's the one the block plays.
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
    /// What its playlist window lists, in order: each file in its playlist
    /// by its place, and not the one playing once it's taken out of it;
    /// without a playlist, the one it plays.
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

    /// Its playlist as `block.playlist.ls` lists it, listed again only once
    /// it changes.
    pub fn playlist_listed(&self) -> Arc<Value> {
        let playing = self.playback.local().source();
        (self.around).listing(playing, || listed(&self.playlist_rows()))
    }

    /// How many files its playlist has: 1, the one it plays, without one.
    pub fn playlist_len(&self) -> usize {
        (self.around.playlist()).map_or(1, |playlist| playlist.sources().len())
    }

    /// The files at `numbers`, from 1, in its playlist, or the one it plays
    /// at 1 without one: none if one of them is not in it.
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

    /// Whether it has a playlist, not just the one it plays.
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

    /// Play the one at `number`, from 1, in its playlist instead, playing
    /// if this one is: nothing if it plays it already. Whether there's one
    /// there.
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

    /// Move the ones at `from`, from 1, in its playlist, in their order,
    /// together to `to`, where the first of them is once moved. Whether
    /// there are some, all in it, with room for them all from `to`.
    pub fn move_in_playlist(&mut self, from: &[usize], to: usize, cx: &mut Context<Self>) -> bool {
        let (Some(from), Some(to)) = (places(from), to.checked_sub(1)) else {
            return false;
        };
        self.edit_playlist(|playlist| playlist.move_to(&from, to), cx)
    }

    /// Take the ones at `numbers`, from 1, out of its playlist: the one
    /// playing plays on, out of it, and the playlist goes on from its first
    /// once it ends. Whether there are some, all in it.
    pub fn remove_from_playlist(&mut self, numbers: &[usize], cx: &mut Context<Self>) -> bool {
        let Some(at) = places(numbers) else {
            return false;
        };
        self.edit_playlist(|playlist| playlist.remove(&at), cx)
    }

    /// Add `sources` to its playlist at `at`, from 1, or after the rest:
    /// folders as the media files in them and playlist files as what they
    /// list, found in the background, as they may be on a network drive.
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

    /// Ask for files and folders to add to its playlist at `at`, from 1,
    /// or after the rest.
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

    /// Save its playlist, or the one it plays, as a playlist file at
    /// `path` (`playlist_file::written`), in the background: noted among
    /// the recent files once it is, and a note saying why not, if not.
    pub fn save_playlist(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        let sources = self.playlist_sources();
        let saving = path.clone();
        let saved = cx.background_spawn(async move {
            let folder = saving.parent().unwrap_or(Path::new("/"));
            let text = playlist_file::written(&sources, folder);
            files::write_theirs(&saving, text.as_bytes())
                .with_context(|| format!("{}", saving.display()))
        });
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            this.update(cx, |block, cx| match saved {
                Ok(()) => {
                    recents::note_source(&Source::File(path), cx);
                    block.note("Saved its playlist", cx);
                }
                Err(err) => {
                    log::warn!("could not save the playlist: {err:#}");
                    block.note(format!("Can't save its playlist: {err:#}"), cx);
                }
            })
            .ok();
        })
    }

    /// Ask where to save its playlist, as `save_playlist` does: beside the
    /// file it plays, if it plays one.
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
