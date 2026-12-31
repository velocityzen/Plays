//! The frame on screen of a player, on Linux.
//!
//! Only the window draws frames there, on the main thread.

use super::OnScreen;

/// The frame on screen of a player, which it alone moves on.
#[derive(Default)]
pub(super) struct Screen(OnScreen);

impl Screen {
    pub(super) fn read(&self) -> &OnScreen {
        &self.0
    }

    pub(super) fn write(&mut self) -> &mut OnScreen {
        &mut self.0
    }
}
