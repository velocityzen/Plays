//! A replacement for Picture in Picture, which this system does not have.
//! `Pip::new` returns an error.

use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, Pixels, Window};

use super::{PipEvent, Playback, Subtitles};
use media::Picture;
use media::framing::Framing;
use media::picture::Look;

/// Returns `false`, because this system has no Picture in Picture.
pub fn supported() -> bool {
    false
}

/// Returns the name of the system for a note.
pub fn system() -> String {
    "this system".into()
}

/// A replacement for the macOS type of the same name. It cannot be created.
pub struct Pip;

impl Pip {
    /// Returns an error, because this system has no Picture in Picture.
    pub fn new(
        _window: &Window,
        _frame: Bounds<Pixels>,
        _live: bool,
        _events: UnboundedSender<PipEvent>,
    ) -> anyhow::Result<Self> {
        anyhow::bail!("there is no Picture in Picture on this system")
    }

    /// Does nothing on this system.
    pub fn show(&mut self, _picture: &Picture, _framing: &Framing, _look: Look) {}

    /// Does nothing on this system.
    pub fn update(&mut self, _playback: Playback) {}

    /// Returns `false`, because the window never opens on this system.
    pub fn start_when_possible(&mut self) -> bool {
        false
    }

    /// Returns `false`, because no frame is ever shown on this system.
    pub fn has_shown(&self) -> bool {
        false
    }

    /// Does nothing on this system.
    pub fn set_layer_visible(&self, _visible: bool) {}

    /// Does nothing on this system.
    pub fn follow_window(&mut self) {}

    /// Returns `picture`, the size without a change.
    pub fn subtitle_size(&self, picture: (u32, u32), _framing: &Framing) -> (u32, u32) {
        picture
    }

    /// Does nothing on this system.
    pub fn set_subtitles(&mut self, _subtitles: Option<Subtitles>) {}
}
