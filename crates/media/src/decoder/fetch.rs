//! Reads a small file over the network with the protocols and options that
//! FFmpeg uses for a stream.

use anyhow::Result;
use ffmpeg_next::Dictionary;
use ffmpeg_safe::Connection;

/// A file that was read completely.
pub struct Fetched {
    pub body: Vec<u8>,
    /// The address of the file after all redirects.
    pub location: String,
}

/// Reads the file at `url` completely, with the FFmpeg options `options`.
///
/// The `certificate` is that of [`Connection::open`]. Returns `None` if the
/// file has more than `limit` bytes. The read ends early when `stop` returns
/// `true`.
///
/// # Errors
///
/// Returns an error if the file cannot be read, or if `stop` ends the read.
pub fn fetch(
    url: &str,
    certificate: Option<&str>,
    options: Dictionary,
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Fetched>> {
    let mut connection = Connection::open(url.as_bytes(), certificate, options, stop)?;
    let Some(body) = connection.read_all(limit, stop)? else {
        return Ok(None);
    };
    let location = connection.location().unwrap_or_else(|| url.to_owned());
    Ok(Some(Fetched { body, location }))
}

#[cfg(test)]
#[path = "tests/fetch.rs"]
pub(super) mod tests;
