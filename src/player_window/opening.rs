//! Opens files, folders, playlist files and streams in a window.
//!
//! They come from the open panel, from a drop, or from the form for URLs. If
//! the user opens several files, Settings → Playback decides where they play:
//! each in its own block, all in one block, or each in its own window. The
//! files of a playlist file always play in one block. Files that are opened
//! and not dropped go to a new window, if Settings say so.

use std::path::PathBuf;

use anyhow::Result;
use futures::channel::oneshot;
use gpui::prelude::*;
use gpui::{AnyWindowHandle, App, Context, Entity, PathPromptOptions};

use crate::block::{Block, Folders};
use crate::id::Id;
use crate::player_window::blocks::window_size_for;
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent, PlayerWindowHandle};
use crate::recents;
use crate::settings::{Settings, SeveralFiles};
use media::playlist_file;
use media::source::{kind_of, media_in};
use media::{Certificates, Source};
use ui::theme::layout::WINDOW_SIZE;

/// The most files that open in a block or a window each at once, a decoder
/// each: macOS lets an app have 256 files open.
const MAX_AT_ONCE: usize = 32;

/// How opened files play, if this is different from the settings.
#[derive(Clone, Debug, Default)]
pub struct Opening {
    /// Whether each file plays as soon as it opens. `None` uses the value in
    /// Settings → Playback.
    pub autoplay: Option<bool>,
    /// Where several files play: in one block each, all in one block, or in
    /// one window each. `None` uses the value in Settings → Playback.
    pub several_files: Option<SeveralFiles>,
    /// Which files of a folder open: only videos, or only sound files. `None`
    /// opens all media files.
    pub kind: Option<file_types::Kind>,
    /// The certificates of the servers of the media, if another Plays casts it
    /// to this one. `None` is for media that is opened here.
    pub received: Option<Certificates>,
}

impl PlayerWindow {
    /// Opens files and folders. See [`open_sources`](Self::open_sources).
    pub fn open_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.open_sources(paths.into_iter().map(Source::File).collect(), cx);
    }

    /// Opens files, the media files in folders, the content of playlist files,
    /// and streams.
    ///
    /// A background task reads the folders and the playlist files, because
    /// they can be on a network drive. The blocks then open in the given
    /// order.
    pub fn open_sources(&mut self, sources: Vec<Source>, cx: &mut Context<Self>) {
        drop(self.open_as(sources, Opening::default(), cx));
    }

    /// Opens `sources` in the same way as
    /// [`open_sources`](Self::open_sources), but as `opening` says.
    ///
    /// The receiver gets the ids of the new blocks, in order. It gets an empty
    /// list if there is nothing to open, and it is canceled if the window
    /// closes first.
    pub fn open_as(
        &mut self,
        sources: Vec<Source>,
        opening: Opening,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Vec<Id>> {
        let (made, blocks) = oneshot::channel();
        let listing = cx.background_spawn(async move { expand(sources, opening.kind) });
        cx.spawn(async move |this, cx| {
            let listed = listing.await;
            if let Ok(opened) = this.update(cx, |this, cx| this.add_players(listed, opening, cx)) {
                made.send(opened).ok();
            }
        })
        .detach();
        blocks
    }

    /// Opens `source` at once, as `opening` says, and returns its block.
    ///
    /// The source is not read as a folder or a playlist file, so use this for
    /// the URL of a stream. Returns `None` if the block opened in its own
    /// window.
    pub fn open_now(
        &mut self,
        source: Source,
        opening: Opening,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Block>> {
        let ids = self.add_players(vec![Listed::One(source)], opening, cx);
        let id = *ids.first()?;
        let blocks = self.all_blocks();
        blocks.into_iter().find(|block| block.read(cx).id() == id)
    }

    /// A block for each of `listed`, one playing them all one after
    /// another, or a window for each, as Settings → Playback say, unless
    /// `opening` says else; a playlist file's in one block either way, and
    /// more than `MAX_AT_ONCE` in one too, with a note saying so. A
    /// window each, the first opens here if nothing is open here yet, and
    /// each other in a window of its own beside the one before. The first
    /// opened here is in front, kept there though the mouse rests on
    /// another. Hands back their ids.
    fn add_players(
        &mut self,
        listed: Vec<Listed>,
        opening: Opening,
        cx: &mut Context<Self>,
    ) -> Vec<Id> {
        let settings = cx.global::<Settings>();
        let several = opening.several_files.unwrap_or(settings.several_files);
        let autoplay = opening.autoplay.unwrap_or(settings.autoplay);
        let count = listed.len();
        let too_many = several != SeveralFiles::Playlist && count > MAX_AT_ONCE;
        let blocks = if too_many || several == SeveralFiles::Playlist {
            to_blocks_as_playlist(listed).into_iter().collect()
        } else {
            to_blocks(listed)
        };
        if blocks.is_empty() {
            return Vec::new();
        }
        let mixer = self.mixer(cx);
        let shown = self.over_video;
        let mut folders = Folders::default();
        let (mut opened, mut alone, mut ids) = (Vec::new(), Vec::new(), Vec::new());
        for ToOpen {
            source,
            playlist,
            from,
        } in blocks
        {
            log::info!("opening {source}");
            if opening.received.is_none() {
                recents::note_source(from.as_ref().unwrap_or(&source), cx);
            }
            let mixer = mixer.clone();
            let block = cx.new(|cx| {
                let mut block = match opening.received.clone() {
                    Some(told) => Block::receiving(source, told, autoplay, mixer, cx),
                    None => Block::new(source, playlist, autoplay, mixer, cx),
                };
                block.set_over_video(shown, cx);
                block.resume(cx);
                block.find_neighbors(&mut folders, cx);
                if too_many {
                    let note = "are too many to open at once: they play one after another";
                    block.note(format!("{count} files {note}"), cx);
                }
                block
            });
            ids.push(block.read(cx).id());
            if several == SeveralFiles::Windows && !self.blocks.is_empty() {
                alone.push(block);
                continue;
            }
            opened.push(block.entity_id());
            self.add_block(block, cx);
        }
        if !alone.is_empty() {
            // Once this window's done, as a window opening draws, and
            // reads every other then.
            let here = self.window;
            cx.defer(move |cx| open_each_alone(alone, here, cx));
        }
        if opened.is_empty() {
            return ids;
        }
        // What's opened shows, with the blocks there already, the first of
        // it in front.
        self.maximized = None;
        let first = opened[0];
        self.active = Some(first);
        self.keyboard_focus = false;
        self.opened = Some(first);
        // Closed one by one from the first, they come in front in the
        // order they opened: each noted as opened after the one after it.
        for &id in opened.iter().rev() {
            self.note_added_block(id);
        }
        self.note_front_block(first);
        self.blocks_changed(cx);
        self.fit_when_known(opened, cx);
        ids
    }

    /// Shows the open panel, and opens the files and folders that the user
    /// selects.
    ///
    /// They open here, or in a new window if Settings say so.
    pub fn prompt_open(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cx.can_select_mixed_files_and_dirs(),
            multiple: true,
            prompt: Some("Open".into()),
        });
        let here = self.window;
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                cx.update(|cx| open_chosen(here, paths, cx)).ok();
            }
        })
        .detach();
    }

    /// Returns the window in which files open, if they are opened from
    /// `window`.
    ///
    /// This is `window` itself if it is empty. Otherwise `new_window` decides
    /// whether a new window opens beside it, and `None` uses the value in
    /// Settings. Returns an error if no window can open.
    pub fn to_open_in(
        window: PlayerWindowHandle,
        new_window: Option<bool>,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        let new = new_window.unwrap_or(cx.global::<Settings>().open_in_new_window);
        let empty = (window.read(cx)).is_ok_and(|player_window| player_window.blocks.is_empty());
        if !new || empty {
            return Ok(window);
        }
        cx.update_window(*window, |_, window, cx| {
            Self::open_window_beside(window, WINDOW_SIZE, cx)
        })
        .unwrap_or_else(|_| Self::open_window(WINDOW_SIZE, cx))
    }

    /// Shows the sheet that asks for a URL over the window.
    pub fn show_open_url(&mut self, cx: &mut Context<Self>) {
        cx.emit(PlayerWindowEvent::Ask(Ask::OpenUrl));
    }
}

/// Open `paths`, chosen in the open panel of the window `here`: there, or
/// in a new window, brought in front, where Settings say so.
fn open_chosen(here: AnyWindowHandle, paths: Vec<PathBuf>, cx: &mut App) {
    let Some(here) = PlayerWindowHandle::of(here) else {
        return;
    };
    let there = PlayerWindow::to_open_in(here, None, cx).unwrap_or_else(|err| {
        log::warn!("can't open a window: {err:#}");
        here
    });
    there
        .update(cx, |player_window, window, cx| {
            if there != here {
                window.activate_window();
            }
            player_window.open_paths(paths, cx);
        })
        .ok();
}

/// Each of `blocks` in a window of its own, the first beside `here` and
/// each other beside the one before; where no window opens, in `here`,
/// rather than not at all.
fn open_each_alone(blocks: Vec<Entity<Block>>, here: AnyWindowHandle, cx: &mut App) {
    let mut beside = here;
    for block in blocks {
        match open_alone(block.clone(), beside, cx) {
            Some(window) => beside = *window,
            None => {
                let id = block.entity_id();
                PlayerWindowHandle::of(here)
                    .and_then(|window| {
                        window
                            .update(cx, |player_window, _, cx| {
                                player_window.take_block(block, cx);
                                player_window.fit_when_known(vec![id], cx);
                            })
                            .ok()
                    })
                    .unwrap_or_else(|| log::warn!("nowhere to open a file"));
            }
        }
    }
}

/// `block` in a window of its own, beside the window `beside` on its
/// screen, sized for a video while it opens and for its own once that's
/// known, as Move Block to New Window opens one; the window, unless none
/// opened.
fn open_alone(
    block: Entity<Block>,
    beside: AnyWindowHandle,
    cx: &mut App,
) -> Option<PlayerWindowHandle> {
    let size = window_size_for(block.read(cx));
    let opened = cx
        .update_window(beside, |_, window, cx| {
            PlayerWindow::open_window_beside(window, size, cx)
        })
        .unwrap_or_else(|_| PlayerWindow::open_window(size, cx));
    let window = opened
        .inspect_err(|err| log::warn!("can't open a window for a file: {err:#}"))
        .ok()?;
    let id = block.entity_id();
    window
        .update(cx, |player_window, _, cx| {
            player_window.take_block(block, cx);
            player_window.fit_when_known(vec![id], cx);
        })
        .ok()?;
    Some(window)
}

/// What's opened, a folder's files and a playlist's found.
#[derive(Debug, PartialEq, Eq)]
enum Listed {
    /// A file or stream, given or in a folder given.
    One(Source),
    /// What a playlist file lists, which plays in one block.
    List {
        /// The playlist file, or its URL, noted among the recent files for
        /// what it lists.
        from: Source,
        sources: Vec<Source>,
    },
}

/// Replace folders with the media files directly inside them, only those
/// of `kind` if there is one, and playlist files with what they list. A
/// playlist that can't be read, or is a stream (HLS), opens as it is.
/// Looks at the disk and the network, so not for the UI thread.
fn expand(sources: Vec<Source>, kind: Option<file_types::Kind>) -> Vec<Listed> {
    let mut listed = Vec::new();
    for source in sources {
        match source {
            Source::File(path) if path.is_dir() => listed.extend(
                media_in(&path)
                    .into_iter()
                    .filter(|file| kind.is_none_or(|kind| kind_of(file) == Some(kind)))
                    .map(|file| Listed::One(Source::File(file))),
            ),
            Source::File(path) if playlist_file::is_playlist_file(&path) => {
                listed.push(match playlist_file::read(&path) {
                    Some(sources) if !sources.is_empty() => Listed::List {
                        from: Source::File(path),
                        sources,
                    },
                    _ => Listed::One(Source::File(path)),
                });
            }
            Source::Url(url) if playlist_file::is_playlist_url(&url) => {
                listed.push(match playlist_file::fetch(&url) {
                    Some(sources) if !sources.is_empty() => Listed::List {
                        from: Source::Url(url),
                        sources,
                    },
                    _ => Listed::One(Source::Url(url)),
                });
            }
            source => listed.push(Listed::One(source)),
        }
    }
    listed
}

/// Returns the media in `sources`, in the order in which one block plays them.
///
/// Folders are replaced by the media files directly in them, and playlist
/// files by their content. This reads the disk and the network, so do not call
/// it on the UI thread.
pub fn expanded(sources: Vec<Source>) -> Vec<Source> {
    to_blocks_as_playlist(expand(sources, None)).map_or_else(Vec::new, |open| open.playlist)
}

/// A block to open: what it plays first, the playlist it plays in turn (if
/// more than that), and the playlist file that listed them.
#[derive(Debug, PartialEq, Eq)]
struct ToOpen {
    source: Source,
    playlist: Vec<Source>,
    from: Option<Source>,
}

/// The one block `listed` opens in, playing them all in turn, what a
/// playlist file lists among the rest; none if there's nothing to play.
/// A playlist file alone is noted as the one opened.
fn to_blocks_as_playlist(listed: Vec<Listed>) -> Option<ToOpen> {
    let from = match listed.as_slice() {
        [Listed::List { from, .. }] => Some(from.clone()),
        _ => None,
    };

    let playlist: Vec<Source> = listed
        .into_iter()
        .flat_map(|listed| match listed {
            Listed::One(source) => vec![source],
            Listed::List { sources, .. } => sources,
        })
        .collect();

    Some(ToOpen {
        source: playlist.first()?.clone(),
        playlist,
        from,
    })
}

/// The blocks `listed` opens in, a block each, but a playlist file's in
/// one, playing what it lists in turn.
fn to_blocks(listed: Vec<Listed>) -> Vec<ToOpen> {
    listed
        .into_iter()
        .filter_map(|listed| match listed {
            Listed::One(source) => Some(ToOpen {
                source,
                playlist: Vec::new(),
                from: None,
            }),
            Listed::List { from, sources } => sources.first().cloned().map(|source| ToOpen {
                source,
                playlist: sources,
                from: Some(from),
            }),
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/opening.rs"]
mod tests;
