//! A block's playlist in a window of its own, beside the video
//! (`PlaylistWindowView`): what it plays, one after another, to pick one
//! to play from, move them, add files and take them out, and save it. One
//! a block, opened for the block in front and showing it wherever it
//! moves, until it closes, as the block does. ⇧P opens and closes it; Add
//! URLs to Playlist… opens it to ask for streams' URLs.

use gpui::{AnyWindowHandle, App, Entity};

use super::Block;
use crate::block::playlist_window_view::PlaylistWindowView;
use crate::block::side::{self, Side};

impl Block {
    /// Whether its playlist window is open.
    pub fn shows_playlist_window(&self) -> bool {
        self.playlist_window.is_open()
    }

    pub(in crate::block) fn playlist_window_side(&mut self) -> &mut Side<PlaylistWindowView> {
        &mut self.playlist_window
    }
}

/// Open the playlist window of `block`, which is in the player window
/// `window`, beside it, or close it, as `turn` has it, given whether it's
/// open; one open comes to the front as it's opened again.
pub fn turn_playlist_window(
    block: &Entity<Block>,
    window: AnyWindowHandle,
    turn: impl FnOnce(bool) -> bool,
    cx: &mut App,
) {
    side::turn::<PlaylistWindowView>(block, window, turn, cx);
}

/// Ask for URLs to add to `block`'s playlist, in a sheet over its
/// playlist window, opened beside `window`, the player window it's in, if
/// it's closed, and brought to the front for the keys.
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
