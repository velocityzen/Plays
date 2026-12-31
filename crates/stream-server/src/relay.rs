//! A stream that the server passes on to a player, byte for byte.
//!
//! When another Plays casts a stream here, its server answers only this
//! computer. A third player cannot open the URL of that stream, also with the
//! certificate of that server. The server here thus fetches the bytes that the
//! third player asks for, and sends them without changes.

use std::iter;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Connection;

use crate::Error;

/// Bytes sent at once.
const CHUNK: usize = 64 * 1024;

/// A stream on another server that the server here passes on.
#[derive(Clone, Debug)]
pub(crate) struct Relay {
    url: String,
    /// The certificate of the server at the URL, in PEM format.
    certificate: String,
    /// The length of the stream in bytes.
    len: u64,
}

impl Relay {
    /// Asks the server at `url` for the length of the stream.
    ///
    /// The server must prove its identity with `certificate`. The function
    /// blocks until the server answers, or until `cancel` becomes `true`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Source`] if `url` is not an HTTPS URL, if the server
    /// does not answer, or if it does not give the length.
    pub fn open(url: &str, certificate: &str, cancel: &Arc<AtomicBool>) -> Result<Self, Error> {
        let failed = |why: String| Error::Source(format!("the stream can't be passed on: {why}"));
        // Only over HTTP can a part of a stream be asked for.
        if !url.starts_with("https://") {
            return Err(failed("it isn't an HTTPS URL".into()));
        }
        let mut relay = Self {
            url: url.to_owned(),
            certificate: certificate.to_owned(),
            len: 0,
        };
        let connection =
            (relay.connect(None, Arc::clone(cancel))).map_err(|err| failed(err.to_string()))?;
        relay.len = (connection.size())
            .ok_or_else(|| failed("its server doesn't say how long it is".into()))?;
        Ok(relay)
    }

    /// Returns the length of the stream in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Fetches `count` bytes, which start at the byte `from`, in chunks.
    ///
    /// Each chunk is fetched when the iterator is asked for it. The iterator
    /// ends early if the other server fails, or when `stop` becomes `true`.
    pub fn bytes(
        &self,
        from: u64,
        count: u64,
        stop: Arc<AtomicBool>,
    ) -> impl Iterator<Item = Vec<u8>> + use<> {
        // The URL has the token that the other server serves the stream by.
        let failed = |err: ffmpeg::Error| log::warn!("passing a stream on failed: {err}");
        // An `end_offset` of 0 asks for all of it.
        let part = (from, from.saturating_add(count));
        let mut connection = (count > 0)
            .then(|| self.connect(Some(part), Arc::clone(&stop)))
            .and_then(|connected| connected.map_err(failed).ok());
        let mut left = count;
        iter::from_fn(move || {
            let most = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
            if most == 0 || stop.load(Ordering::Relaxed) {
                return None;
            }
            let mut chunk = vec![0; most];
            let read = connection.as_mut()?.read(&mut chunk);
            let read = read.map_err(failed).unwrap_or(0);
            if read == 0 {
                connection = None;
                return None;
            }
            chunk.truncate(read);
            left -= read as u64;
            Some(chunk)
        })
    }

    /// A connection to the stream, for the bytes from the first of `part` up
    /// to the second, or for all of them.
    fn connect(
        &self,
        part: Option<(u64, u64)>,
        stop: Arc<AtomicBool>,
    ) -> Result<Connection<impl Fn() -> bool + use<>>, ffmpeg::Error> {
        let mut options = ffmpeg_safe::network_options();
        if let Some((from, to)) = part {
            options.set("offset", &from.to_string());
            options.set("end_offset", &to.to_string());
        }
        let stopped = move || stop.load(Ordering::Relaxed);
        Connection::open(
            self.url.as_bytes(),
            Some(&self.certificate),
            options,
            stopped,
        )
    }
}

#[cfg(test)]
#[path = "tests/relay.rs"]
mod tests;
