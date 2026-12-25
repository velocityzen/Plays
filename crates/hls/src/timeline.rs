//! Where a media playlist's segments play: one found by its time, its
//! address or its number, matched with another version's, and a live
//! stream's playlist, read again, placed on the timeline of the one before.

use std::time::Duration;

use crate::{MediaPlaylist, Start};

/// How many segments from the end of a live stream's playlist it starts,
/// as FFmpeg starts one.
pub const LIVE_START: usize = 3;
/// The least a live stream's playlist is kept before it is read again, in
/// seconds.
pub const RELOAD_LEAST: f64 = 0.5;
/// The most a live stream's playlist is kept before it is read again, in
/// seconds.
pub const RELOAD_MOST: f64 = 60.0;

impl MediaPlaylist {
    /// The segment playing at `seconds` on its timeline: the first before
    /// it starts, the last after it ends.
    pub fn at(&self, seconds: f64) -> usize {
        (self.segments.iter())
            .rposition(|segment| segment.start <= seconds)
            .unwrap_or(0)
    }

    /// The segment at `url` whose bytes start at `offset`, if that is
    /// said, else the one at `url` alone.
    pub fn find(&self, url: &str, offset: Option<u64>) -> Option<usize> {
        self.segments.iter().position(|segment| {
            segment.url.as_str() == url && segment.range.map(|(start, _)| start) == offset
        })
    }

    /// Segment `at` of `from`, another version's playlist, as a segment of
    /// this one. Of a live stream, the one with the same number, as FFmpeg
    /// matches them. Else the same, as versions are cut and numbered alike,
    /// or else the one playing when it starts. The last past either's end.
    pub fn segment_like(&self, from: &MediaPlaylist, at: usize) -> usize {
        if !(self.ended && from.ended) {
            return self.numbered(from.sequence_of(at));
        }
        let last = self.segments.len().saturating_sub(1);
        if from.segments.len() == self.segments.len() && from.sequence == self.sequence {
            return at.min(last);
        }
        (from.segments.get(at)).map_or(last, |segment| self.at(segment.start))
    }

    /// The media sequence number of segment `at`, listed or not.
    pub fn sequence_of(&self, at: usize) -> u64 {
        self.sequence.saturating_add(at as u64)
    }

    /// The segment numbered `sequence`: the first if it is no longer
    /// listed, the last if it is not listed yet.
    pub fn numbered(&self, sequence: u64) -> usize {
        let at = sequence.saturating_sub(self.sequence);
        let last = self.segments.len().saturating_sub(1);
        usize::try_from(at).map_or(last, |at| at.min(last))
    }

    /// Whether it lists the segment numbered `sequence`, or only segments
    /// after it.
    pub fn reaches(&self, sequence: u64) -> bool {
        sequence < self.sequence_of(self.segments.len())
    }

    /// The segment it starts playing at: a live stream's third from the
    /// end, as FFmpeg's, and the first of one that ends.
    pub fn start(&self) -> usize {
        if self.ended {
            0
        } else {
            self.segments.len().saturating_sub(LIVE_START)
        }
    }

    /// Where it asks to start, on its timeline, as its master playlist
    /// says, `master`, or else itself (RFC 8216, 4.3.5): where the segment
    /// playing there starts, or exactly there if it asks for that and ends.
    /// Past either end, at its first segment or its last. A live stream
    /// starts no nearer its end than at `start`.
    pub fn asked_start(&self, master: Option<Start>) -> Option<f64> {
        let Start { offset, precise } = master.or(self.start)?;
        let (first, last) = (self.segments.first()?, self.segments.last()?);
        let end = last.start + last.duration;
        let at = offset + if offset < 0.0 { end } else { first.start };
        if precise && self.ended && (first.start..end).contains(&at) {
            return Some(at);
        }
        let mut segment = self.at(at);
        if !self.ended {
            segment = segment.min(self.start());
        }
        Some(self.segments[segment].start)
    }

    /// Moved onto the timeline of `by`, read before of it or of another
    /// version or rendition numbered alike: a segment both list, by number,
    /// starts where it does in `by`. With none, its first follows `by`'s
    /// last, as many segments on as their numbers say, each as long as
    /// `by`'s last.
    pub fn place(&mut self, by: &MediaPlaylist) {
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

    /// How long a live stream's playlist is kept before it is read again:
    /// as long as its last segment, as FFmpeg keeps one, from half a second
    /// to a minute.
    pub fn reload_after(&self) -> Duration {
        let last = (self.segments.last()).map_or(0.0, |segment| segment.duration);
        Duration::from_secs_f64(last.clamp(RELOAD_LEAST, RELOAD_MOST))
    }
}

#[cfg(test)]
#[path = "tests/timeline.rs"]
mod tests;
