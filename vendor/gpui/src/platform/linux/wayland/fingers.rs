//! Plays: fingers on a touchpad as they scroll. Wayland sends how far, and
//! then that they lifted; gpui's events say where such a scroll starts and
//! ends, as macOS's do.

use wayland_client::protocol::wl_pointer::AxisSource;

use crate::TouchPhase;

/// What the compositor said of the fingers, for its next frame, and
/// whether they scroll.
#[derive(Default)]
pub(super) struct Fingers {
    scrolling: bool,
    /// They stopped scrolling one way, or both.
    pub(super) lifted: bool,
    /// They, or the wheel, go the other way than it scrolls.
    pub(super) inverted: bool,
}

impl Fingers {
    /// At a frame, in which `source` `scrolled` or not: where in their
    /// scroll the fingers are, and whether they go the other way than it
    /// does. They end it once, lifted with nothing more to scroll; what
    /// isn't fingers, as a wheel, neither starts nor ends.
    pub(super) fn frame(&mut self, source: AxisSource, scrolled: bool) -> (TouchPhase, bool) {
        let lifted = std::mem::take(&mut self.lifted);
        let inverted = std::mem::take(&mut self.inverted);
        let phase = match (self.scrolling, scrolled) {
            (false, true) if source == AxisSource::Finger => {
                self.scrolling = true;
                TouchPhase::Started
            }
            (true, false) if lifted => {
                self.scrolling = false;
                TouchPhase::Ended
            }
            _ => TouchPhase::Moved,
        };
        (phase, inverted)
    }
}

#[cfg(test)]
#[path = "tests/fingers.rs"]
mod tests;
