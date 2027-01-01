//! The playback engine of Plays.
//!
//! The crate opens media files and network streams, decodes them with FFmpeg
//! on its own threads, and keeps picture, sound and subtitles together. It
//! does not draw anything. The application takes the current picture from a
//! player and draws it with gpui.
//!
//! To play a file:
//!
//! 1. Create a [`Mixer`] with [`output::mixer`], and an [`AudioOutput`] that
//!    plays it. All players of one output share its mixer.
//! 2. Open a [`Source`] with [`Player::open`]. The call returns at once, and
//!    the player opens the source in the background.
//! 3. Call [`Player::tick`] each time you draw, then draw [`Player::frame`].
//! 4. Control the playback with methods such as [`Player::play`],
//!    [`Player::pause`] and [`Player::seek`].
//!
//! Other modules work without a player:
//!
//! - [`probe`] reads what a file contains.
//! - [`still`] decodes one frame at its full size, for a screenshot.
//! - [`tags`] reads the title, artist and album of a file.
//! - [`playlist_file`] reads and writes playlist files.
//!
//! # Features
//!
//! - `testing` adds the `testing` module, with helpers and media for tests.
//! - `smoke` counts the frames that are drawn outside the main thread, for
//!   automated runs of the application.
//!
//! # Examples
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use media::clock::Time;
//! use media::filtering::SharedFilters;
//! use media::frame_cache::{Files, Sharing};
//! use media::nudge::Nudge;
//! use media::picking::Wanted;
//! use media::picture::SharedTone;
//! use media::{AudioOutput, Certificates, Effects, Player, PlayerOptions, Resources, Source, output};
//!
//! let mixer = output::mixer(Time::System);
//! let mut output = AudioOutput::with_mixer(mixer.clone());
//! if let Err(err) = output.play_through(None, |_event| {}) {
//!     eprintln!("The video plays without sound: {err}");
//! }
//!
//! let options = PlayerOptions {
//!     autoplay: true,
//!     looping: false,
//!     volume: 1.0,
//!     effects: Effects::default(),
//!     max_short_side: None,
//!     hardware_decoding: true,
//!     live_recording: 0,
//!     wanted: Wanted::default(),
//!     tone: SharedTone::default(),
//!     filters: SharedFilters::default(),
//!     prefetch: true,
//!     certificates: Certificates::default(),
//!     previews: false,
//!     time: Time::System,
//!     nudge: Nudge::default(),
//!     resources: Resources::new(),
//! };
//! let source = Source::File("movie.mkv".into());
//! let mut player = Player::open(source, Some(mixer), options);
//! // One for all players: they share the memory for decoded frames.
//! let mut files = Files::new(Sharing::SHARED);
//!
//! while !player.has_played_out() && player.error().is_none() {
//!     player.tick();
//!     drop(player.share_frames(&mut files));
//!     if let Some(picture) = player.frame() {
//!         // Draw the picture here.
//!         println!("{:?} at {:.2} s", picture.size(), player.position());
//!     }
//!     std::thread::sleep(Duration::from_millis(8));
//! }
//! ```

pub mod added;
pub mod audio;
pub mod canvas;
mod certificates;
pub mod chapters;
pub mod clock;
mod contents;
mod cover;
pub mod decoder;
pub mod details;
pub mod dovi;
mod external;
pub mod filtering;
pub mod fitting;
pub mod frame_cache;
pub mod framing;
pub mod hdr;
mod kept;
mod listening;
pub mod loudness;
mod mesh;
mod moving;
pub mod nudge;
pub mod orientation;
pub mod output;
mod pace;
pub mod picking;
pub mod picture;
pub mod player;
pub mod playlist_file;
pub mod pressure;
pub mod probe;
pub mod raw;
#[cfg(any(target_os = "macos", test))]
mod refreshes;
mod resources;
#[cfg(test)]
#[path = "tests/mod_samples.rs"]
mod samples;
pub mod source;
pub mod speaker_encoders;
pub mod spectrum;
pub mod speech;
pub mod sphere;
pub mod still;
pub mod subtitles;
pub mod tags;
pub mod tempo;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
pub mod time;
pub mod tracks;
pub mod units;
#[cfg(target_os = "macos")]
pub mod videotoolbox;
// Its math is tested on macOS too, where frames are surfaces instead.
#[cfg(any(not(target_os = "macos"), test, feature = "testing"))]
pub mod yuv;
pub mod zoom;

pub use audio::Mixer;
pub use certificates::Certificates;
pub use effects::{
    BAND_FREQUENCIES, BANDS, Bands, Effects, Equalizer, MAX_BAND_GAIN, MAX_VOLUME, PresetFormat,
};
pub use external::text_encoding;
pub use orientation::Orientation;
pub use output::AudioOutput;
pub use picture::Picture;
pub use player::{Player, PlayerOptions};
pub use resources::{POLICY, Resources};
pub use source::{Neighbors, Source};
pub use tags::Tags;

/// Returns the version of the FFmpeg libraries that this program uses.
pub fn ffmpeg_version() -> gpui::SharedString {
    // SAFETY: av_version_info returns a static, NUL-terminated string.
    let version = unsafe { std::ffi::CStr::from_ptr(ffmpeg_next::ffi::av_version_info()) };
    version.to_string_lossy().into_owned().into()
}
