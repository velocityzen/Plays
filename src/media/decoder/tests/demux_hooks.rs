//! How a test fails or holds a player's demux thread, whether it has
//! work, and the helpers tests queue packets and count them with.

use std::collections::VecDeque;
use std::sync::Arc;

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;
use parking_lot::Mutex;

use super::{Demuxer, FILE_READ_AHEAD, Feed, Landing, PacketQueue, Packets};
use crate::testing::Gate;

/// Where a test holds the next seek a demux thread carries out, if it
/// does.
pub(in crate::media::decoder) type SeekHeld = Arc<Mutex<Option<Arc<Gate>>>>;

/// Where a test holds a read a demux thread makes after its next seek, if
/// it does: the how manyeth, counted from 1.
pub(in crate::media::decoder) type ReadHeld = Arc<Mutex<Option<(usize, Arc<Gate>)>>>;

/// A file whose name starts so has its demux thread panic once it's open,
/// as a bug would make it: the tests' only way to have one.
pub const PANICS_IN_DEMUX: &str = "panics-in-demux";

/// A file whose name starts so has its demux thread's seeks fail, as
/// FFmpeg's do in a file it can't seek in: the tests' only way to have
/// one.
pub const SEEKS_FAIL: &str = "seeks-fail";

/// Panic, as the test asked, if the file `name` is one to.
pub(in crate::media::decoder) fn demuxing(name: &str) {
    if name.starts_with(PANICS_IN_DEMUX) {
        panic!("the demux thread failing, as the test asked");
    }
}

/// `feed`, its seeks failing if the file `name` is one whose seeks are to,
/// the next held where `held` says, and a read after it where
/// `read_held` says, as a test asks.
pub(in crate::media::decoder) fn fed<F: Feed>(
    feed: F,
    name: &str,
    held: SeekHeld,
    read_held: ReadHeld,
) -> Seeks<F> {
    Seeks {
        feed,
        ok: VecDeque::new(),
        then: !name.starts_with(SEEKS_FAIL),
        held,
        read_held,
        reads_left: None,
    }
}

/// `feed`, its seeks going as `ok` says, each in turn, then as `then`
/// says: failing as FFmpeg's do in a file it can't seek in, if not. The
/// next is held at the gate `held` holds, if it holds one, and a read
/// after it where `read_held` says.
pub(in crate::media::decoder) struct Seeks<F> {
    pub(in crate::media::decoder) feed: F,
    pub(in crate::media::decoder) ok: VecDeque<bool>,
    pub(in crate::media::decoder) then: bool,
    pub(in crate::media::decoder) held: SeekHeld,
    pub(in crate::media::decoder) read_held: ReadHeld,
    /// How many reads are left till the one held after the last seek,
    /// with it, and its gate.
    pub(in crate::media::decoder) reads_left: Option<(usize, Arc<Gate>)>,
}

impl<F> Seeks<F> {
    /// Whether the next seek goes, once a test lets it, if it holds it.
    /// The reads after it count down to one a test holds, if it does.
    fn goes(&mut self) -> Result<(), ffmpeg::Error> {
        let held = self.held.lock().take();
        if let Some(gate) = held {
            gate.pass();
        }
        if let Some(read) = self.read_held.lock().take() {
            self.reads_left = Some(read);
        }
        if self.ok.pop_front().unwrap_or(self.then) {
            Ok(())
        } else {
            Err(ffmpeg::Error::Other {
                errno: ffmpeg::util::error::ENOSYS,
            })
        }
    }
}

impl<F: Feed> Feed for Seeks<F> {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        if let Some((left, gate)) = &mut self.reads_left {
            *left = left.saturating_sub(1);
            if *left == 0 {
                gate.pass();
                self.reads_left = None;
            }
        }
        self.feed.read()
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        self.goes()?;
        self.feed.seek_before(target, by)
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.goes()?;
        self.feed.seek_after(target)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        self.feed.ends_before(index, seconds)
    }

    fn go_live(&mut self, first: Option<(usize, f64)>, name: &str) -> Landing {
        self.feed.go_live(first, name)
    }
}

impl Demuxer {
    /// Whether its demux thread has work to carry out, which nothing but
    /// the machine holds up: a seek or a rewind, or, reading a file as
    /// files are read, room to read more. Not a network stream's reading,
    /// which can wait on the network without end. As its packets say, so
    /// that no race with its thread decides it.
    pub(in crate::media::decoder) fn has_work(&self) -> bool {
        let packets = self.packets.lock();
        if packets.stopped || self.shared.stopped() {
            return false;
        }
        let reads_a_file = self.limits == FILE_READ_AHEAD;
        packets.seek.is_some()
            || packets.rewind.is_some()
            || (reads_a_file && packets.wants_more(self.limits, self.delay()))
    }

    /// Whether a seek is on its way: asked, asked again meanwhile or not,
    /// till its demux thread lands it, or stops.
    pub(in crate::media::decoder) fn seeking(&self) -> bool {
        let packets = self.packets.lock();
        packets.seek.is_some() && !packets.stopped
    }
}

impl PacketQueue {
    /// How many packets are queued.
    pub(in crate::media::decoder) fn len(&self) -> usize {
        self.packets.len()
    }
}

impl Packets {
    /// Queue `packet` as the demux thread does.
    pub(in crate::media::decoder) fn read(&mut self, packet: Packet) {
        self.push(packet);
    }
}
