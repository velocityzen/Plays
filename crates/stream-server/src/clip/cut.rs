//! Which packets of each track go in a clip, and at which times.
//!
//! The time at which the clip starts is 0 in it. A track is copied, so a clip
//! can hold a little more than was asked for:
//!
//! - Copied video starts at a keyframe. It ends after the frames that the last
//!   one needs to decode, so that no frame is missing in the middle.
//! - The first packet of sound can start before the clip does. A container
//!   that can say so hides that part.
//! - Subtitles that show when the clip starts or ends are shortened.

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;

use crate::seeking::EPSILON;

/// The copied video of a clip.
pub(super) struct VideoCut {
    /// When its keyframe shows, in the time base of the stream.
    from: i64,
    /// Frames that show before this go in the clip, in the time base of the
    /// stream.
    to: f64,
    /// When the last frame in the clip ends, in the time base of the stream.
    ends: i64,
    /// The usual length of a frame.
    frame: i64,
    /// The packets read that show too late. A later one can need them.
    held: Vec<Packet>,
    state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Its keyframe is still to come.
    Before,
    Inside,
    After,
}

impl VideoCut {
    /// Creates the cut from the keyframe that shows at `from` to the time
    /// `to`. Both are in the time base of the stream, as is `frame`, the usual
    /// length of a frame.
    pub(super) fn new(from: i64, to: f64, frame: i64) -> Self {
        Self {
            from,
            to,
            ends: from,
            frame,
            held: Vec::new(),
            state: State::Before,
        }
    }

    /// Takes the next packet in the order of the file, and returns those that
    /// go in the clip now.
    ///
    /// A frame can need one that shows after it. If a frame needs one that
    /// shows after the end, the clip goes on to that one.
    pub(super) fn take(&mut self, packet: Packet) -> Vec<Packet> {
        let Some(shown) = packet.pts().or(packet.dts()) else {
            return Vec::new();
        };
        if self.state == State::Before && packet.is_key() && shown >= self.from {
            self.state = State::Inside;
        }
        // Frames after a keyframe that show before it need those before it.
        if self.state != State::Inside || shown < self.from {
            return Vec::new();
        }
        if (shown as f64) < self.to {
            let mut ready = std::mem::take(&mut self.held);
            // This one needs those, so all frames up to them go in too.
            let last = ready.iter().filter_map(Packet::pts).max();
            self.to = last.map_or(self.to, |last| self.to.max((last + 1) as f64));
            ready.push(packet);
            for packet in &mut ready {
                let shown = packet.pts().or(packet.dts()).unwrap_or(shown);
                let length = self.length(packet, shown);
                packet.set_duration(length);
                self.ends = self.ends.max(shown + length);
            }
            return ready;
        }
        // No packet after this one shows before it is decoded.
        if packet.dts().unwrap_or(shown) as f64 >= self.to {
            self.end();
        } else {
            self.held.push(packet);
        }
        Vec::new()
    }

    /// Ends the cut. No packet goes in the clip after this.
    pub(super) fn end(&mut self) {
        self.state = State::After;
        self.held.clear();
    }

    pub(super) fn has_ended(&self) -> bool {
        self.state == State::After
    }

    /// Whether its keyframe was found.
    pub(super) fn has_started(&self) -> bool {
        self.state != State::Before
    }

    /// When its keyframe shows, in the time base of the stream.
    pub(super) fn from(&self) -> i64 {
        self.from
    }

    /// When the last frame in the clip ends, in the time base of the stream.
    /// This can be later than it was asked for, see `take`.
    pub(super) fn ends(&self) -> i64 {
        self.ends
    }

    /// How long `packet`, shown at `shown`, is in the clip. One that is longer
    /// than frames usually are ends where the clip does.
    fn length(&self, packet: &Packet, shown: i64) -> i64 {
        let length = match packet.duration() {
            length if length > 0 => length,
            _ => self.frame,
        };
        let left = self.to.ceil() as i64 - shown;
        length.min(left.max(self.frame))
    }
}

/// How the times of a track change on the way into a clip.
#[derive(Clone, Copy, Debug)]
pub(super) struct Moved {
    /// The length of a tick of the stream, in seconds.
    pub(super) time_base: f64,
    /// Where the timeline of the file starts, in seconds.
    pub(super) origin: f64,
    /// What times after `origin` are multiplied by.
    pub(super) speed: f64,
    /// How much later the track plays, in seconds.
    pub(super) delay: f64,
}

impl Moved {
    /// When something at `ts` plays, in seconds of the file's timeline.
    pub(super) fn plays(&self, ts: i64) -> f64 {
        (ts as f64 * self.time_base - self.origin) * self.speed + self.origin + self.delay
    }

    /// The time of the file at which something is that plays at `time`.
    pub(super) fn stored(&self, time: f64) -> f64 {
        (time - self.delay - self.origin) / self.speed + self.origin
    }

    fn length(&self, ticks: i64) -> f64 {
        ticks.max(0) as f64 * self.time_base * self.speed
    }

    fn ticks(&self, seconds: f64) -> i64 {
        (seconds / self.time_base).round() as i64
    }
}

/// What comes of a packet of sound.
pub(super) enum Heard {
    /// It ends before the clip starts.
    Before,
    /// It goes in the clip, with its times in it.
    Inside(Packet),
    /// It starts after the clip ends. The packet is as it was.
    After(Packet),
}

/// Places a packet of sound in a clip from `from` to `to`, in seconds of the
/// file's timeline.
pub(super) fn sound(mut packet: Packet, moved: &Moved, (from, to): (f64, f64)) -> Heard {
    let Some(ts) = packet.pts().or(packet.dts()) else {
        return Heard::Before;
    };
    let starts = moved.plays(ts);
    if starts + moved.length(packet.duration()) <= from + EPSILON && starts < from - EPSILON {
        return Heard::Before;
    }
    if starts >= to - EPSILON {
        return Heard::After(packet);
    }
    // All of its packets move as far, so none comes closer to the next.
    let by = moved.ticks(moved.delay - from);
    packet.set_pts(Some(ts + by));
    packet.set_dts(packet.dts().or(Some(ts)).map(|dts| dts + by));
    Heard::Inside(packet)
}

/// The subtitles of a track that go in a clip.
///
/// Bitmap subtitles say when they show, but not for how long: each shows until
/// the next one. So the last one before the clip starts can still show in it.
#[derive(Default)]
pub(super) struct Cues {
    /// The last packet before the clip that does not say how long it shows.
    before: Option<Packet>,
}

impl Cues {
    /// Takes the next packet, and returns those that go in a clip from `from`
    /// to `to`, with their times in it.
    pub(super) fn take(
        &mut self,
        mut packet: Packet,
        moved: &Moved,
        (from, to): (f64, f64),
    ) -> Vec<Packet> {
        let Some(ts) = packet.pts().or(packet.dts()) else {
            return Vec::new();
        };
        let (starts, length) = (moved.plays(ts), moved.length(packet.duration()));
        if starts >= to - EPSILON {
            return self.start(moved);
        }
        let until_next = length == 0.0;
        if until_next && starts < from {
            self.before = Some(packet);
            return Vec::new();
        }
        let ends = (starts + length).min(to);
        let mut ready = self.start(moved);
        if until_next || ends > from + EPSILON {
            place(&mut packet, moved, (starts - from).max(0.0));
            if !until_next {
                packet.set_duration(moved.ticks(ends - starts.max(from)).max(1));
            }
            ready.push(packet);
        }
        ready
    }

    /// The packet that still shows when the clip starts, if there is one,
    /// moved to its start. Only the first call returns it.
    pub(super) fn start(&mut self, moved: &Moved) -> Vec<Packet> {
        let mut before = self.before.take();
        if let Some(packet) = &mut before {
            place(packet, moved, 0.0);
        }
        before.into_iter().collect()
    }
}

/// Have `packet` show `at` seconds into the clip.
fn place(packet: &mut Packet, moved: &Moved, at: f64) {
    let at = Some(moved.ticks(at));
    packet.set_pts(at);
    packet.set_dts(at);
}

#[cfg(test)]
#[path = "tests/cut.rs"]
mod tests;
