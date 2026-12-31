//! Decode times for video packets that have none.
//!
//! A muxer needs packets with increasing decode times, but Matroska stores
//! only the times at which pictures show. FFmpeg calculates the decode times
//! from the packets that it reads. After a seek, the first packets have no
//! decode time, or a keyframe has one that is too late. This module supplies
//! the correct times.

use ffmpeg::Packet;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::StreamSetup;

/// The most pictures held for one whose time is known: as many as FFmpeg
/// reorders.
const MAX_HELD: usize = 16;
/// The most packets beside them held with them, as the picture may stand
/// still.
const MAX_BESIDE: usize = 512;

/// Gives a video stream's packets the times they lack, as they're read.
pub(crate) struct DecodeTimes {
    /// The stream's index.
    stream: usize,
    /// How many of its pictures are decoded before one shown before them,
    /// at most.
    reordered: usize,
    /// How long a picture lasts, in the stream's ticks, where its rate is
    /// known.
    frame: Option<i64>,
    /// The packets of every stream read since its first, while they wait
    /// for one after that whose time is known; `None` once it came.
    held: Option<Vec<Packet>>,
    /// When its last packet passed on is decoded.
    last: Option<i64>,
}

impl DecodeTimes {
    /// For `input`'s `video` stream; none where its pictures are shown as
    /// they come, which FFmpeg has decoded as they show.
    pub(crate) fn of(input: &Input, video: Option<usize>) -> Option<Self> {
        Self::of_setup(&StreamSetup::of(&input.stream(video?)?))
    }

    /// As `of`, for the video stream of `setup`.
    pub(crate) fn of_setup(setup: &StreamSetup) -> Option<Self> {
        let ticks = f64::from(setup.time_base).recip();
        let frame =
            (setup.frame_rate).map(|rate| (ticks / f64::from(rate)).round().max(1.0) as i64);
        let reordered = ffmpeg_safe::reordered(&setup.parameters);
        (reordered > 0).then(|| Self::new(setup.index, reordered, frame))
    }

    fn new(stream: usize, reordered: usize, frame: Option<i64>) -> Self {
        Self {
            stream,
            reordered,
            frame,
            held: Some(Vec::new()),
            last: None,
        }
    }

    /// Take a packet read, and pass on those that wait no longer, in the
    /// order they were read.
    pub(crate) fn pass(&mut self, mut packet: Packet) -> Vec<Packet> {
        let pictured = packet.stream() == self.stream;
        let Some(held) = &mut self.held else {
            if pictured {
                self.follow(&mut packet);
            }
            return vec![packet];
        };
        if held.is_empty() && !pictured {
            return vec![packet];
        }
        // The first's own may be later than the next one's.
        let known = packet.dts().filter(|_| pictured && !held.is_empty());
        held.push(packet);
        if let Some(known) = known {
            return self.let_go(known.saturating_add(1));
        }
        let pictures = (held.iter())
            .filter(|packet| packet.stream() == self.stream)
            .count();
        if pictures >= MAX_HELD || held.len() - pictures >= MAX_BESIDE {
            return self.rest();
        }
        Vec::new()
    }

    /// Those still held, as none whose time is known comes, or not soon.
    pub(crate) fn rest(&mut self) -> Vec<Packet> {
        let held = self.held.as_deref().unwrap_or_default();
        let shown: Vec<(i64, i64)> = (held.iter())
            .filter(|packet| packet.stream() == self.stream)
            .filter_map(|packet| Some((packet.pts()?, self.length(packet))))
            .collect();
        let Some(&(first, length)) = shown.iter().min() else {
            // Nothing says when any shows.
            return self.held.take().unwrap_or_default();
        };
        // The first to show does so once as many as are reordered are
        // decoded before it.
        let to_come = self.reordered.saturating_sub(shown.len()) as i64;
        self.let_go(first.saturating_sub(length.saturating_mul(to_come)))
    }

    /// Those held, each of the video's decoded when it says, where that's
    /// before the next is, else a picture's length before it; the last's
    /// next is at `next`.
    fn let_go(&mut self, mut next: i64) -> Vec<Packet> {
        let mut held = self.held.take().unwrap_or_default();
        for packet in held.iter_mut().rev() {
            if packet.stream() != self.stream {
                continue;
            }
            let known = packet.dts().filter(|dts| *dts < next);
            let at = known.unwrap_or_else(|| next.saturating_sub(self.length(packet)));
            set(packet, at);
            self.last = self.last.or(Some(at));
            next = at;
        }
        held
    }

    /// Have a `packet` of the video's that doesn't say decoded a picture's
    /// length after the last.
    fn follow(&mut self, packet: &mut Packet) {
        if packet.dts().is_none()
            && let Some(last) = self.last
        {
            set(packet, last.saturating_add(self.length(packet)));
        }
        self.last = packet.dts();
    }

    fn length(&self, packet: &Packet) -> i64 {
        self.frame.unwrap_or_else(|| packet.duration().max(1))
    }
}

/// Have `packet` decoded `at` a time, and shown then if it doesn't say when,
/// as Matroska's shown before the file starts don't.
fn set(packet: &mut Packet, at: i64) {
    packet.set_dts(Some(at));
    if packet.pts().is_none() {
        packet.set_pts(Some(at));
    }
}

#[cfg(test)]
#[path = "tests/decode_times.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/decode_times_properties.rs"]
mod properties;
