//! Serving media to TVs and speakers over HTTP. A protocol's crate tells a
//! device to play a URL; this crate makes that URL: the file as it is when
//! the device plays it, else HLS (or, for DLNA TVs, an MPEG-TS stream) with
//! each track copied when the device decodes it and re-encoded when it
//! doesn't. Video is re-encoded on the computer's hardware encoder only.
//! On macOS a frame stays on the GPU from decoder to encoder: scaled,
//! adjusted, fitted to SDR and its subtitles blended in, in one pass.
//! Subtitles are served beside it, as WebVTT and SRT, or drawn into video
//! that's re-encoded: bitmap ones, and text ones drawn as the app draws
//! them. Another Plays gets its media over TLS, on the same port, and is
//! told the certificate it's served with.
//!
//! ```no_run
//! use stream_server::{CastRequest, Profile, Server, Source};
//!
//! // Listening where the device reaches this computer once a cast has a
//! // URL of it.
//! let server = Server::on("[::]:0".parse().unwrap());
//! let cast = server.add(
//!     CastRequest::new(Source::File("movie.mkv".into()), Profile::default()),
//!     "192.168.1.20:0".parse().unwrap(),
//! )?;
//! println!("tell the TV to play {} ({})", cast.url(), cast.mime());
//! # Ok::<(), stream_server::Error>(())
//! ```

mod adjust;
mod avcc;
#[cfg(any(not(target_os = "macos"), test, feature = "testing"))]
mod blend;
mod certificate;
#[cfg(target_os = "macos")]
mod convert;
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
mod segments;
mod server;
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
pub use error::Error;
pub use media::{
    AudioInfo, Listed, MediaInfo, Opened, Opener, Place, Source, Stopped, StreamInfo, StreamKind,
    VideoInfo,
};
#[cfg(target_os = "macos")]
pub use metal_textures::Textures;
pub use plan::{AudioPlan, Delivery, Pick, Plan, VideoPlan};
pub use profile::{AudioCodec, Container, FULL_HD, Hdr, Profile, Segments, UHD, VideoCodec};
pub use server::{Cast, CastRequest, Load, Server};
pub use subtitles::SubtitleSource;
pub use text::TextDrawing;

/// FFmpeg's set-up, its network's too, once, before anything of it is
/// used.
fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Err(err) = ffmpeg_safe::init() {
            log::warn!("FFmpeg didn't initialize: {err}");
        }
    });
}
