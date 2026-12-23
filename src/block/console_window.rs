//! The console in a window of its own, beside the video, where the
//! block's tracks, picture and delays change too (`ConsoleWindowView`):
//! one a block, opened for the block in front and showing it wherever it
//! moves, until it closes, as the block does. ⌥~ opens and closes it.

use gpui::{AnyWindowHandle, App, Entity};

use super::Block;
use crate::block::console_window_view::ConsoleWindowView;
use crate::block::side::{self, Side};

impl Block {
    /// Whether its console window is open.
    pub fn shows_console_window(&self) -> bool {
        self.console_window.is_open()
    }

    pub(in crate::block) fn console_window_side(&mut self) -> &mut Side<ConsoleWindowView> {
        &mut self.console_window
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
    side::turn::<ConsoleWindowView>(block, window, turn, cx);
}

#[cfg(test)]
#[path = "tests/console_window.rs"]
mod tests;
