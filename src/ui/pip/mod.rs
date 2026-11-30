//! Native Picture in Picture, on macOS 12 and later: a block's video in the
//! system's own floating window, over every app and Space, with its play,
//! pause and skip buttons. Plays decodes the video itself, so the frames the
//! block would show go to an `AVSampleBufferDisplayLayer`, one by one as they
//! are due, which AVKit shows in that window (`mac`), as the block shows
//! them: cropped, at its aspect ratio, Dolby Vision reshaped (`reshape`),
//! with its gamma (`gamma`) and the subtitles showing burned in
//! (`burn_in`). Elsewhere there is no Picture
//! in Picture, and `Pip::new` says so.

use std::sync::Arc;

use gpui::{ContentTransform, TextSystem};

use subtitles::bitmap::Image;
use subtitles::render::raster::Paint;

#[cfg(target_os = "macos")]
mod burn_in;
#[cfg(target_os = "macos")]
mod gamma;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod reshape;
#[cfg(target_os = "macos")]
mod turn;
#[cfg(target_os = "macos")]
pub use mac::{Pip, supported};
#[cfg(not(target_os = "macos"))]
#[path = "mod+linux.rs"]
mod linux;
#[cfg(not(target_os = "macos"))]
pub use linux::{Pip, supported};

/// What the Picture in Picture window asks of its block, or says happened.
// Only macOS's sends them, and reads the subtitles.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug)]
pub enum PipEvent {
    /// Its play or pause button.
    SetPlaying(bool),
    /// Its skip buttons: seek this many seconds.
    Skip(f64),
    /// It is showing the video.
    Started,
    /// It closed, or handed the video back.
    Stopped,
    /// It couldn't open.
    Failed(String),
    /// Its button to go back: bring the block's window forward.
    Restore,
}

/// Where playback is, for the window's buttons and progress.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    pub playing: bool,
    pub position: f64,
    /// `None` while it isn't known, and for live streams, which can't be
    /// skipped through.
    pub duration: Option<f64>,
}

/// The subtitles showing, for frames of `size` pixels as they show (turned).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Subtitles {
    pub size: (u32, u32),
    /// Text, laid out over a picture `TEXT_HEIGHT` tall.
    pub text: Vec<Paint>,
    /// Bitmaps, where they go on the picture as it shows and how to sample
    /// them there.
    pub bitmaps: Vec<(Image, [f32; 4], ContentTransform)>,
    pub text_system: Arc<TextSystem>,
}
