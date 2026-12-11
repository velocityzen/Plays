//! A block's playlist in a window of its own, beside the video
//! (`PlaylistWindowView`): what it plays, one after another, to pick one
//! to play from, move them, add files and take them out, and save it. One
//! a block, opened for the block in front and showing it wherever it
//! moves, until it closes, as the block does. ⇧P opens and closes it.

use gpui::{AnyWindowHandle, App, Entity, WindowHandle};

use super::Block;
use crate::block::playlist_window_view::PlaylistWindowView;

impl Block {
    /// Whether its playlist window is open.
    pub fn shows_playlist_window(&self) -> bool {
        self.playlist_window.is_some()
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
    let open = block.read(cx).playlist_window;
    match (open, turn(open.is_some())) {
        (Some(handle), true) => {
            handle
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        }
        // Its view, let go as it goes, tells its block (`closed`).
        (Some(handle), false) => {
            handle
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
        (None, true) => match PlaylistWindowView::open_window(block, window, cx) {
            Ok(handle) => block.update(cx, |block, cx| {
                block.playlist_window = Some(handle);
                cx.notify();
            }),
            Err(err) => log::error!("could not open the playlist window: {err:#}"),
        },
        (None, false) => {}
    }
}

/// `handle`, a playlist window of `block`'s, closed: unless another took
/// its place, it has none open.
pub(in crate::block) fn closed(
    block: &Entity<Block>,
    handle: WindowHandle<PlaylistWindowView>,
    cx: &mut App,
) {
    block.update(cx, |block, cx| {
        if block.playlist_window == Some(handle) {
            block.playlist_window = None;
            cx.notify();
        }
    });
}

#[cfg(test)]
#[path = "tests/playlist_window.rs"]
mod tests;
