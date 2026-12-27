//! The console in a window of its own, beside the video (`ConsoleWindowView`).
//!
//! The user can also change the tracks, the picture and the delays there. Each
//! block has at most one such window. It stays with its block if the block
//! moves to another window, and it closes with the block. ⌥~ opens and closes
//! it for the block in front.

use gpui::{AnyWindowHandle, App, Entity};

use super::Block;
use crate::block::console_window_view::ConsoleWindowView;
use crate::block::side::{self, Side};

impl Block {
    /// Returns `true` if the console window of the block is open.
    pub fn shows_console_window(&self) -> bool {
        self.console_window.is_open()
    }

    pub(in crate::block) fn console_window_side(&mut self) -> &mut Side<ConsoleWindowView> {
        &mut self.console_window
    }
}

/// Opens or closes the console window of `block`.
///
/// `window` is the player window of the block, and the console opens beside
/// it. `turn` gets the current state and returns the new one. If the console
/// window is open and must stay open, it comes to the front.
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
