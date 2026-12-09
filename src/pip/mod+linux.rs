//! No Picture in Picture: `Pip::new` says so.

use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, Pixels, Window};

use super::{PipEvent, Playback, Subtitles};
use crate::media::Picture;
use crate::media::framing::Framing;

/// Picture in Picture isn't there on this system.
pub fn supported() -> bool {
    false
}

/// The system, as a note names it.
pub fn system() -> String {
    "this system".into()
}

/// Stands in for macOS's, which this system doesn't have.
pub struct Pip;

impl Pip {
    pub fn new(
        _window: &Window,
        _frame: Bounds<Pixels>,
        _live: bool,
        _events: UnboundedSender<PipEvent>,
    ) -> anyhow::Result<Self> {
        anyhow::bail!("there is no Picture in Picture on this system")
    }

    pub fn show(&mut self, _picture: &Picture, _framing: &Framing) {}

    pub fn update(&mut self, _playback: Playback) {}

    pub fn start_when_possible(&mut self) -> bool {
        false
    }

    pub fn has_shown(&self) -> bool {
        false
    }

    pub fn set_layer_visible(&self, _visible: bool) {}

    pub fn follow_window(&mut self) {}

    pub fn subtitle_size(&self, picture: (u32, u32), _framing: &Framing) -> (u32, u32) {
        picture
    }

    pub fn set_subtitles(&mut self, _subtitles: Option<Subtitles>) {}
}
