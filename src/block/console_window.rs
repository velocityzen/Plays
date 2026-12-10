//! The console in a window of its own, beside the video, where the
//! block's tracks, picture and delays change too (`ConsoleWindowView`):
//! one a block, opened for the block in front and showing it wherever it
//! moves, until it closes, as the block does. ⌥~ opens and closes it.

use gpui::{AnyWindowHandle, App, Entity, WindowHandle};

use super::Block;
use crate::block::console_window_view::ConsoleWindowView;

impl Block {
    /// Whether its console window is open.
    pub fn shows_console_window(&self) -> bool {
        self.console_window.is_some()
    }
}

/// Open the console window of `block`, which is in the player window
/// `window`, beside it, or close it, as `turn` has it, given whether it's
/// open; one open comes to the front as it's opened again.
pub fn turn_console_window(
    block: &Entity<Block>,
    window: AnyWindowHandle,
    turn: impl FnOnce(bool) -> bool,
    cx: &mut App,
) {
    let open = block.read(cx).console_window;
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
        (None, true) => match ConsoleWindowView::open_window(block, window, cx) {
            Ok(handle) => block.update(cx, |block, cx| {
                block.console_window = Some(handle);
                cx.notify();
            }),
            Err(err) => log::error!("could not open the console window: {err:#}"),
        },
        (None, false) => {}
    }
}

/// `handle`, a console window of `block`'s, closed: unless another took
/// its place, it has none open.
pub(in crate::block) fn closed(
    block: &Entity<Block>,
    handle: WindowHandle<ConsoleWindowView>,
    cx: &mut App,
) {
    block.update(cx, |block, cx| {
        if block.console_window == Some(handle) {
            block.console_window = None;
            cx.notify();
        }
    });
}

#[cfg(test)]
#[path = "tests/console_window.rs"]
mod tests;
