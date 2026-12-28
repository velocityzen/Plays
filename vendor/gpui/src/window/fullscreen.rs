//! Plays: how a window goes full screen, and on which display, and
//! where it is put (see PLAYS.md).

use crate::{Bounds, DisplayId, FullscreenStyle, Pixels, Window};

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

    /// Whether the window is on its way to full screen, from when it was
    /// told to go there until it is there, or macOS couldn't take it there.
    /// Only macOS takes a while, with a Space of its own. As it ends, those
    /// who observe the window's bounds are told.
    pub fn is_entering_fullscreen(&self) -> bool {
        self.platform_window.is_entering_fullscreen()
    }

    /// Go full screen on `display` rather than where the window is. On
    /// X11 the window moves there first, as window managers put a window
    /// full screen on the monitor it is on; on Wayland the compositor is
    /// asked for that output, and may keep it where it is. macOS goes full
    /// screen where the window is, so move it there first.
    pub fn fullscreen_on(&self, display: DisplayId) {
        self.platform_window.fullscreen_on(display);
    }

    /// Move the window to `bounds`, at that size, in the terms of
    /// `window_bounds`. Only X11 lets apps place their windows; elsewhere
    /// this does nothing.
    pub fn set_frame(&self, bounds: Bounds<Pixels>) {
        self.platform_window.set_frame(bounds);
    }
}

#[cfg(test)]
#[path = "tests/fullscreen.rs"]
mod tests;
