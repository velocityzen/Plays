//! Plays: how a window goes full screen (see PLAYS.md).

use crate::{FullscreenStyle, Window};

impl Window {
    /// How the window goes full screen from now on
    /// (`toggle_fullscreen`); one full screen now leaves the way it came.
    /// Only macOS has a choice.
    pub fn set_fullscreen_style(&self, style: FullscreenStyle) {
        self.platform_window.set_fullscreen_style(style);
    }

    /// How the window goes full screen.
    pub fn fullscreen_style(&self) -> FullscreenStyle {
        self.platform_window.fullscreen_style()
    }
}

#[cfg(test)]
#[path = "tests/fullscreen.rs"]
mod tests;
