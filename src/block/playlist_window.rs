//! The playlist of a block in a window of its own, beside the video
//! (`PlaylistWindowView`).
//!
//! The window lists the files that play one after another. The user can play,
//! move, add and remove files there, and save the playlist. Each block has at
//! most one such window. It stays with its block if the block moves to another
//! window, and it closes with the block.
//!
//! ⇧P opens and closes the window for the block in front. The menu item Add
//! URLs to Playlist… opens it and asks for the URLs of streams.

use gpui::{AnyWindowHandle, App, Entity};

use super::Block;
use crate::block::playlist_window_view::PlaylistWindowView;
use crate::block::side::{self, Side};

impl Block {
    /// Returns `true` if the playlist window of the block is open.
    pub fn shows_playlist_window(&self) -> bool {
        self.playlist_window.is_open()
    }

    pub(in crate::block) fn playlist_window_side(&mut self) -> &mut Side<PlaylistWindowView> {
        &mut self.playlist_window
    }
}

/// Opens or closes the playlist window of `block`.
///
/// `window` is the player window of the block, and the playlist opens beside
/// it. `turn` gets the current state and returns the new one. If the playlist
/// window is open and must stay open, it comes to the front.
pub fn turn_playlist_window(
    block: &Entity<Block>,
    window: AnyWindowHandle,
    turn: impl FnOnce(bool) -> bool,
    cx: &mut App,
) {
    side::turn::<PlaylistWindowView>(block, window, turn, cx);
}

/// Asks for URLs to add to the playlist of `block`, in a sheet over its
/// playlist window.
///
/// If the playlist window is closed, it opens beside `window`, the player
/// window of the block. It comes to the front and takes the keyboard.
pub fn ask_for_playlist_urls(block: &Entity<Block>, window: AnyWindowHandle, cx: &mut App) {
    turn_playlist_window(block, window, |_| true, cx);
    if let Some(handle) = block.read(cx).playlist_window.open() {
        handle
            .update(cx, |view, window, cx| {
                window.activate_window();
                view.ask_for_urls(None, window, cx);
            })
            .ok();
    }
}

#[cfg(test)]
#[path = "tests/playlist_window.rs"]
mod tests;
