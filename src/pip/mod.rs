//! Picture in Picture on macOS 26 and later.
//!
//! The video of a block plays in a floating window of the system, over all
//! apps and Spaces. That window has buttons to play, pause and skip.
//!
//! Plays decodes the video itself. It gives each frame, when it is due, to an
//! `AVSampleBufferDisplayLayer`, which AVKit shows in the floating window
//! (`os`). AVKit is the media interface framework of Apple. The frames look as
//! they do in the block. The crop, the aspect ratio, Dolby Vision, the gamma
//! and the subtitles are applied on the GPU (`compose`).
//!
//! Other systems have no Picture in Picture, and [`Pip::new`] returns an error
//! there.

use std::sync::Arc;

use gpui::{SharedString, TextSystem, WindowTextSystem};
use subtitles::CueContent;
use subtitles::render::Places;

use crate::settings::SubtitleStyle;
use crate::time::Seconds;
use media::framing::Framing;

#[cfg(target_os = "macos")]
#[path = "compose+macos.rs"]
mod compose;
#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "mod+linux.rs"]
mod os;

pub use os::{Pip, supported, system};

/// What the Picture in Picture window asks of its block, or says happened.
// Only macOS's sends them, and reads the subtitles.
/// A request from the Picture in Picture window to its block, or a change of
/// that window.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug)]
pub enum PipEvent {
    /// The play or pause button was pressed. The value is `true` for play.
    SetPlaying(bool),
    /// A skip button was pressed. The value is the number of seconds, and is
    /// negative for a skip back.
    Skip(Seconds),
    /// The window opened and shows the video.
    Started,
    /// The window closed, or gave the video back to the block.
    Stopped,
    /// The window did not open. The value is the reason.
    Failed(String),
    /// The button to go back was pressed. The block must bring its window to
    /// the front.
    Restore,
}

/// The state of playback, for the buttons and the progress bar of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    pub playing: bool,
    pub position: f64,
    /// The length in seconds.
    ///
    /// It is `None` if it is not known, and for a live stream, which has no
    /// skip buttons.
    pub duration: Option<f64>,
}

/// The subtitles to draw over the frames.
///
/// `size` is the size of the frames in pixels, after they are rotated.
/// `framing` is how the block shows the video. The subtitles are drawn exactly
/// as the player draws them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Subtitles<'a> {
    pub size: (u32, u32),
    pub cues: &'a [Arc<CueContent>],
    pub style: &'a SubtitleStyle,
    pub font: &'a SharedString,
    pub framing: &'a Framing,
    /// The places of ASS or SSA lines that collided. They are kept while the
    /// layout stays the same.
    pub places: &'a mut Places,
    /// The text system of the window, which lays out the text.
    pub text_system: &'a WindowTextSystem,
    /// The text system that draws the glyphs.
    pub fonts: Arc<TextSystem>,
}
