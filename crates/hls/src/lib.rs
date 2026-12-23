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
pub use timeline::{LIVE_START, RELOAD_LEAST, RELOAD_MOST};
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
