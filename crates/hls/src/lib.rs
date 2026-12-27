//! Reads HLS playlists.
//!
//! An HLS stream has two kinds of playlist, defined in [RFC 8216]:
//!
//! - A [`Master`] playlist lists the versions of a stream, called variants,
//!   and the [`Rendition`]s that go with them, such as audio tracks and
//!   subtitles.
//! - A [`MediaPlaylist`] lists the [`Segment`]s of one variant or rendition.
//!   Each segment is a short piece of media at its own address.
//!
//! Call [`is_master`] to learn which kind you have, then parse it. This crate
//! does no network access. You fetch the text, and you pass the URL that it
//! came from so that relative addresses can be resolved.
//!
//! A live stream has no end, so its media playlist is read again and again.
//! [`MediaPlaylist::align_to`] puts each new copy on the timeline of the copy
//! before it, and [`MediaPlaylist::reload_after`] says when to read the next
//! one.
//!
//! # Examples
//!
//! Pick the variant with the highest bitrate:
//!
//! ```
//! use hls::{Master, is_master};
//! use url::Url;
//!
//! let text = "\
//! #EXTM3U
//! #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360
//! low.m3u8
//! #EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080
//! high.m3u8
//! ";
//! let url = Url::parse("https://example.com/show/main.m3u8").unwrap();
//!
//! assert!(is_master(text));
//! let master = Master::parse(text, &url)?;
//! let best = master
//!     .variants
//!     .iter()
//!     .max_by_key(|variant| variant.bandwidth())
//!     .unwrap();
//!
//! assert_eq!(best.resolution(), Some((1920, 1080)));
//! assert_eq!(best.url.as_str(), "https://example.com/show/high.m3u8");
//! # Ok::<(), hls::Error>(())
//! ```
//!
//! [RFC 8216]: https://datatracker.ietf.org/doc/html/rfc8216

#![forbid(unsafe_code)]

mod attributes;
mod error;
pub mod master;
pub mod media;
mod timeline;
mod variables;

pub use attributes::Attributes;
pub use error::Error;
pub use master::{Master, Rendition, Variant, is_master};
pub use media::{Key, Map, MediaPlaylist, Segment, Start};
pub use timeline::{LIVE_START, MAX_RELOAD, MIN_RELOAD};
pub use variables::Variables;

use url::Url;

/// The lines of a playlist's `text` that say something: trimmed, the
/// first without a byte order mark, none empty.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
}

/// `uri`, relative to `base`, made whole, as a browser makes it.
fn join(base: &Url, uri: &str) -> Result<Url, Error> {
    base.join(uri).map_err(|_| Error::BadUri(uri.to_owned()))
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/lib_fuzz.rs"]
mod fuzz;
