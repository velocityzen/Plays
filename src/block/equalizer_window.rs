//! The equalizer of a block in a window of its own, beside the video
//! (`EqualizerWindowView`).
//!
//! Each block has at most one such window. It stays with its block if the
//! block moves to another window, and it closes with the block.

use gpui::{AnyWindowHandle, App, Entity};

use super::Block;
use crate::block::equalizer_window_view::EqualizerWindowView;
use crate::block::side::{self, Side};

impl Block {
    /// Returns `true` if the equalizer window of the block is open.
    pub fn shows_equalizer_window(&self) -> bool {
        self.equalizer_window.is_open()
    }

    pub(in crate::block) fn equalizer_window_side(&mut self) -> &mut Side<EqualizerWindowView> {
        &mut self.equalizer_window
    }
}

/// Opens or closes the equalizer window of `block`.
///
/// `window` is the player window of the block, and the equalizer opens beside
/// it. `turn` gets the current state and returns the new one. If the equalizer
/// window is open and must stay open, it comes to the front.
pub fn turn_equalizer_window(
    block: &Entity<Block>,
    window: AnyWindowHandle,
    turn: impl FnOnce(bool) -> bool,
    cx: &mut App,
) {
    side::turn::<EqualizerWindowView>(block, window, turn, cx);
}

#[cfg(test)]
#[path = "tests/equalizer_window.rs"]
mod tests;
