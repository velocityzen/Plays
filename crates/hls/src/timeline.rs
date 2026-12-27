//! The timeline of a media playlist.
//!
//! These methods find a segment by its time, address or number, and match the
//! segments of two versions of a stream. They also keep the timeline of a live
//! stream continuous each time that its playlist is read again.

use std::time::Duration;

use crate::{MediaPlaylist, Start};

/// The number of segments between the start position and the end of a live
/// playlist. FFmpeg uses the same number.
pub const LIVE_START: usize = 3;
/// The shortest time to wait before a live playlist is read again, in seconds.
pub const MIN_RELOAD: f64 = 0.5;
/// The longest time to wait before a live playlist is read again, in seconds.
pub const MAX_RELOAD: f64 = 60.0;

impl MediaPlaylist {
    /// Returns the index of the segment that plays at `seconds` on the
    /// timeline.
    ///
    /// A time before the first segment gives the first index, and a time after
    /// the end gives the last index.
    pub fn index_at(&self, seconds: f64) -> usize {
        (self.segments.iter())
            .rposition(|segment| segment.start <= seconds)
            .unwrap_or(0)
    }

    /// Returns the index of the segment with this address and byte offset.
    ///
    /// Pass `None` as the `offset` to find a segment that is a whole file.
    pub fn find(&self, url: &str, offset: Option<u64>) -> Option<usize> {
        self.segments.iter().position(|segment| {
            segment.url.as_str() == url && segment.range.map(|(start, _)| start) == offset
        })
    }

    /// Returns the index in this playlist that matches the segment `at` in
    /// `from`, the playlist of another version of the same stream.
    ///
    /// - For a live stream, the segments match by sequence number.
    /// - For a stream that ended, the indexes are the same if both playlists
    ///   have the same number of segments and the same first sequence number.
    /// - For all other streams, the segments match by start time.
    ///
    /// The result is never past the last segment of this playlist.
    pub fn matching_index(&self, from: &MediaPlaylist, at: usize) -> usize {
        if !(self.ended && from.ended) {
            return self.index_of(from.sequence_of(at));
        }
        let last = self.segments.len().saturating_sub(1);
        if from.segments.len() == self.segments.len() && from.sequence == self.sequence {
            return at.min(last);
        }
        (from.segments.get(at)).map_or(last, |segment| self.index_at(segment.start))
    }

    /// Returns the sequence number of the segment at index `at`. The index can
    /// be past the end of the list.
    pub fn sequence_of(&self, at: usize) -> u64 {
        self.sequence.saturating_add(at as u64)
    }

    /// Returns the index of the segment with this sequence number.
    ///
    /// If the playlist no longer lists the segment, this is the first index.
    /// If the playlist does not list it yet, this is the last index.
    pub fn index_of(&self, sequence: u64) -> usize {
        let at = sequence.saturating_sub(self.sequence);
        let last = self.segments.len().saturating_sub(1);
        usize::try_from(at).map_or(last, |at| at.min(last))
    }

    /// Returns `true` if the playlist lists the segment with this sequence
    /// number, or lists only later segments.
    pub fn reaches(&self, sequence: u64) -> bool {
        sequence < self.sequence_of(self.segments.len())
    }

    /// Returns the index of the segment where playback starts by default.
    ///
    /// A live stream starts [`LIVE_START`] segments before its end. All other
    /// streams start at the first segment.
    pub fn default_start(&self) -> usize {
        if self.ended {
            0
        } else {
            self.segments.len().saturating_sub(LIVE_START)
        }
    }

    /// Returns the start time that the stream asks for, in seconds on the
    /// timeline.
    ///
    /// The start position of the `master` playlist has priority over the
    /// position in this playlist. See RFC 8216, section 4.3.5. The result is
    /// `None` when neither playlist sets a position, or when this playlist has
    /// no segments.
    ///
    /// The result is the start of the segment that contains the position. It
    /// is the exact position only if the playlist asks for that and the stream
    /// is not live. A position outside the playlist moves to the first or the
    /// last segment. A live stream never starts later than
    /// [`default_start`](Self::default_start).
    pub fn requested_start(&self, master: Option<Start>) -> Option<f64> {
        let Start { offset, precise } = master.or(self.start)?;
        let (first, last) = (self.segments.first()?, self.segments.last()?);
        let end = last.start + last.duration;
        let at = offset + if offset < 0.0 { end } else { first.start };
        if precise && self.ended && (first.start..end).contains(&at) {
            return Some(at);
        }
        let mut segment = self.index_at(at);
        if !self.ended {
            segment = segment.min(self.default_start());
        }
        Some(self.segments[segment].start)
    }

    /// Moves this playlist onto the timeline of `by`, an earlier playlist of
    /// the same stream.
    ///
    /// The earlier playlist can also be one of another version or rendition,
    /// if both number their segments in the same way. A segment that both
    /// playlists list gets the start time that it has in `by`.
    ///
    /// If they have no segment in common, the sequence numbers give the number
    /// of segments between the two playlists. Each missing segment counts as
    /// long as the last segment of `by`.
    pub fn align_to(&mut self, by: &MediaPlaylist) {
        let shared = self.segments.iter().enumerate().find_map(|(at, segment)| {
            let there = self.sequence_of(at).checked_sub(by.sequence)?;
            let there = by.segments.get(usize::try_from(there).ok()?)?;
            Some(there.start - segment.start)
        });
        let shift = shared.or_else(|| {
            let (first, last) = (self.segments.first()?, by.segments.last()?);
            let last_number = by.sequence_of(by.segments.len() - 1);
            let on = self.sequence as f64 - last_number as f64;
            Some(last.start + on * last.duration - first.start)
        });
        for segment in &mut self.segments {
            segment.start += shift.unwrap_or(0.0);
        }
    }

    /// Returns the time to wait before a live playlist is read again.
    ///
    /// This is the duration of the last segment, but never less than
    /// [`MIN_RELOAD`] or more than [`MAX_RELOAD`]. FFmpeg also waits for
    /// the duration of the last segment.
    pub fn reload_after(&self) -> Duration {
        let last = (self.segments.last()).map_or(0.0, |segment| segment.duration);
        Duration::from_secs_f64(last.clamp(MIN_RELOAD, MAX_RELOAD))
    }
}

#[cfg(test)]
#[path = "tests/timeline.rs"]
mod tests;
