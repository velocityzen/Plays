//! An HTTP server that sends media to TVs and speakers in a form that they can
//! play.
//!
//! This crate makes the URL of the media. Another crate, for the protocol of
//! the device, tells the device to play that URL. The server does the least
//! work that the device needs:
//!
//! - A file that the device can play goes to it without changes.
//! - Other media goes as HLS (HTTP Live Streaming, a playlist of short
//!   segments), or as one continuous stream.
//! - The server copies each track that the device decodes, and re-encodes the
//!   others.
//!
//! Video is re-encoded only on a hardware encoder. Without one,
//! [`Server::add`] returns [`Error::NoEncoder`].
//!
//! To cast media to a device, do these steps:
//!
//! 1. Create a [`Server`] with [`Server::on`], and a [`Served`], which holds the
//!    casts of the server.
//! 2. Make a [`CastRequest`] with the [`Source`] and the [`Profile`] of the
//!    device.
//! 3. Call [`Server::add`] with the address of the device. It returns a
//!    [`Cast`].
//! 4. Tell the device to play [`Cast::url`], which has the MIME type
//!    [`Cast::mime`].
//! 5. Call [`Server::remove`] when playback ends.
//!
//! # Subtitles
//!
//! The server sends text subtitles beside the media, as WebVTT and SRT. It can
//! also draw subtitles into video that it re-encodes. Bitmap subtitles are
//! always drawn into the video. For text subtitles, see [`CastRequest::text`].
//!
//! # Clips
//!
//! A [`Clip`] is a part of a file, saved as a file of its own. It does not use
//! the server, but the same code copies and re-encodes its tracks.
//!
//! # Access
//!
//! The server listens only while a cast has a URL of the server. Each cast has
//! a random token in its URLs, and only the device of the cast gets an answer.
//! A device with the profile [`Profile::player()`] gets its media over TLS,
//! see [`Cast::certificate_of`].
//!
//! # Features
//!
//! - `testing` adds the `testing` module, with helpers for tests and
//!   benchmarks.
//! - `vulkan` compiles the code that draws subtitles on the GPU on Linux. No
//!   cast uses it yet.
//!
//! # Examples
//!
//! ```no_run
//! use std::sync::{Arc, Mutex};
//!
//! use stream_server::{CastRequest, Profile, Served, Server, Source};
//!
//! let served = Arc::new(Mutex::new(Served::default()));
//! let mut server = Server::on("[::]:0".parse().unwrap(), move |work| {
//!     work(&mut served.lock().unwrap());
//! });
//! let request = CastRequest::new(Source::File("movie.mkv".into()), Profile::default());
//! let device = "192.168.1.20:0".parse().unwrap();
//!
//! let cast = server.add(request, device)?;
//! println!("Tell the TV to play {} ({})", cast.url(), cast.mime());
//!
//! // Playback ended.
//! server.remove(&cast);
//! # Ok::<(), stream_server::Error>(())
//! ```

mod adjust;
mod avcc;
#[cfg(any(not(target_os = "macos"), test, feature = "testing"))]
mod blend;
mod certificate;
mod clip;
#[cfg(target_os = "macos")]
mod convert;
mod decode_times;
mod encode;
mod error;
mod hdr;
mod http;
mod hvcc;
mod job;
mod layer;
mod listening;
mod media;
#[cfg(target_os = "macos")]
mod metal_textures;
mod mux;
mod overlay;
mod plan;
mod playlist;
mod profile;
mod relay;
mod seeking;
mod segments;
mod served;
mod server;
mod sound;
mod subtitles;
mod sync;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod text;
#[cfg(all(target_os = "linux", any(test, feature = "vulkan")))]
mod vulkan;
mod wav;

#[cfg(test)]
#[path = "tests/stream_server.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/stream_server_hardware.rs"]
mod hardware;

#[cfg(test)]
#[path = "tests/stream_server_samples.rs"]
mod samples;

pub use adjust::Adjustments;
pub use clip::{
    Clip, ClipFormat, ClipRequest, ClipSource, ClipStream, ClipWay, Saved, StreamPackets,
};
pub use encode::Encoders;
pub use error::Error;
pub use media::{
    AudioInfo, Listed, MediaInfo, Opened, Opener, Place, Source, Stopped, StreamInfo, StreamKind,
    VideoInfo,
};
#[cfg(target_os = "macos")]
pub use metal_textures::Textures;
pub use plan::{AudioPlan, Delivery, Pick, Plan, VideoPlan};
pub use profile::{AudioCodec, Container, FULL_HD, Hdr, Profile, Segments, UHD, VideoCodec};
pub use served::{Load, Served};
pub use server::{Cast, CastRequest, Server};
pub use sound::SoundEffects;
pub use subtitles::SubtitleSource;
pub use text::TextDrawing;

/// FFmpeg's set-up, its network's too, before anything of it is used.
fn init() {
    if let Err(err) = ffmpeg_safe::init() {
        log::warn!("FFmpeg didn't initialize: {err}");
    }
}
