//! Media playback engine: FFmpeg decoding, a shared audio mixer and clocks.

pub mod added;
pub mod audio;
pub mod canvas;
pub mod chapters;
pub mod clock;
pub mod decoder;
pub mod details;
pub mod dovi;
mod external;
pub mod filtering;
pub mod fitting;
pub mod frame_cache;
pub mod framing;
pub mod hdr;
pub(crate) mod hooks;
mod moving;
pub mod nudge;
pub mod orientation;
pub mod output;
pub mod picking;
pub mod picture;
pub mod player;
pub mod playlist_file;
pub mod pressure;
pub mod probe;
pub mod raw;
#[cfg(test)]
#[path = "tests/mod_samples.rs"]
mod samples;
pub mod source;
pub mod speech;
pub mod still;
pub mod subtitles;
pub mod tempo;
#[cfg(test)]
#[path = "tests/mod.rs"]
pub(crate) mod tests;
pub mod tracks;
#[cfg(target_os = "macos")]
pub(crate) mod videotoolbox;
// Its math is tested on macOS too, where frames are surfaces instead.
#[cfg(any(not(target_os = "macos"), test))]
pub mod yuv;

pub use audio::Mixer;
pub use external::text_encoding;
pub use orientation::Orientation;
pub use output::AudioOutput;
pub use picture::Picture;
pub use player::{Player, PlayerOptions};
pub use source::{Neighbors, Source};

/// The version of the FFmpeg the app runs with, which is built into it.
pub fn ffmpeg_version() -> gpui::SharedString {
    // SAFETY: av_version_info returns a static, NUL-terminated string.
    let version = unsafe { std::ffi::CStr::from_ptr(ffmpeg_next::ffi::av_version_info()) };
    version.to_string_lossy().into_owned().into()
}
