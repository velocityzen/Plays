//! A fetch as it comes, piece by piece.

use std::time::{Duration, Instant};

use crate::Sample;

/// A fetch under way: when it was asked for, how long it says it is, and
/// each piece as it came. Its throughput leaves out the first piece, as
/// dash.js does: that piece's time holds the wait for the answer, not
/// only the download.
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
    /// A fetch asked for at `asked`, of `size` bytes if it says.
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

    /// `bytes` came at `at`. A piece of none is left out.
    pub fn piece(&mut self, at: Instant, bytes: u64) {
        if bytes == 0 {
            return;
        }
        self.first.get_or_insert((at, bytes));
        self.last = Some(at);
        self.bytes += bytes;
        self.pieces += 1;
    }

    /// When it was asked for.
    pub fn asked(&self) -> Instant {
        self.asked
    }

    /// How long it says it is, in bytes.
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// How many bytes came.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// How many pieces came.
    pub fn pieces(&self) -> usize {
        self.pieces
    }

    /// When its first piece came.
    pub fn first(&self) -> Option<Instant> {
        self.first.map(|(at, _)| at)
    }

    /// How fast it came after its first piece, and over how long: none
    /// before a second piece. A time under 1 ms counts as 1 ms.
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
