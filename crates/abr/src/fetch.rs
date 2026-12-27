//! The progress of a single fetch.

use std::time::{Duration, Instant};

use crate::Sample;

/// A segment that is being fetched, and the pieces of it that arrived.
///
/// The first piece is not part of the measured speed. The time before it
/// includes the wait for the server to answer, so it does not show how fast
/// the download is. The dash.js library does the same.
#[derive(Clone, Debug)]
pub struct Fetch {
    asked: Instant,
    size: Option<u64>,
    /// When the first piece came, and its bytes.
    first: Option<(Instant, u64)>,
    last: Option<Instant>,
    bytes: u64,
    pieces: usize,
}

impl Fetch {
    /// Creates a record of a fetch that was requested at `asked`.
    ///
    /// Pass the `size` in bytes if the server gave one.
    pub fn new(asked: Instant, size: Option<u64>) -> Self {
        Self {
            asked,
            size,
            first: None,
            last: None,
            bytes: 0,
            pieces: 0,
        }
    }

    /// Records that a piece of `bytes` bytes arrived at the time `at`. An
    /// empty piece is ignored.
    pub fn piece(&mut self, at: Instant, bytes: u64) {
        if bytes == 0 {
            return;
        }
        self.first.get_or_insert((at, bytes));
        self.last = Some(at);
        self.bytes += bytes;
        self.pieces += 1;
    }

    /// Returns the time of the request.
    pub fn asked(&self) -> Instant {
        self.asked
    }

    /// Returns the full size in bytes, if it is known.
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// Returns the number of bytes that arrived so far.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Returns the number of pieces that arrived so far.
    pub fn pieces(&self) -> usize {
        self.pieces
    }

    /// Returns the time when the first piece arrived.
    pub fn first(&self) -> Option<Instant> {
        self.first.map(|(at, _)| at)
    }

    /// Returns the download speed after the first piece, and the time that it
    /// was measured over.
    ///
    /// Returns `None` until the second piece arrives. A time below 1
    /// millisecond counts as 1 millisecond.
    pub fn sample(&self) -> Option<Sample> {
        let (first, first_bytes) = self.first?;
        if self.pieces < 2 {
            return None;
        }
        let took = self
            .last?
            .saturating_duration_since(first)
            .max(Duration::from_millis(1));
        let bits = (self.bytes - first_bytes) as f64 * 8.0;
        Some(Sample {
            rate: bits / took.as_secs_f64(),
            took,
        })
    }
}

#[cfg(test)]
#[path = "tests/fetch.rs"]
mod tests;
