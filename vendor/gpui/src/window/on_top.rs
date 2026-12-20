//! Plays: a window kept above other apps' windows (see PLAYS.md).

use crate::Window;

impl Window {
    /// Keep the window above other apps' windows, or put it back
    /// among them. On macOS it drops back while it is full screen, and
    /// comes up again after; Wayland has no way to do it.
    pub fn set_on_top(&self, on_top: bool) {
        self.platform_window.set_on_top(on_top);
    }

    /// Whether the window is above other apps' windows now.
    pub fn is_on_top(&self) -> bool {
        self.platform_window.is_on_top()
    }

    /// Whether Mission Control shows the window, and ⌘` goes to it
    /// among the app's windows, floating or not (macOS; elsewhere always).
    pub fn is_in_mission_control(&self) -> bool {
        self.platform_window.is_in_mission_control()
    }
}

#[cfg(test)]
#[path = "tests/on_top.rs"]
mod tests;
