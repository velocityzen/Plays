//! How a test fails a player's demux thread, and the helpers tests queue
//! packets and count them with.

use std::collections::VecDeque;

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;

use super::{Feed, Landing, PacketQueue, Packets};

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

/// `feed`, its seeks failing if the file `name` is one whose seeks are to.
pub(in crate::media::decoder) fn fed<F: Feed>(feed: F, name: &str) -> Seeks<F> {
    Seeks {
        feed,
        ok: VecDeque::new(),
        then: !name.starts_with(SEEKS_FAIL),
    }
}

/// `feed`, its seeks going as `ok` says, each in turn, then as `then`
/// says: failing as FFmpeg's do in a file it can't seek in, if not.
pub(in crate::media::decoder) struct Seeks<F> {
    pub(in crate::media::decoder) feed: F,
    pub(in crate::media::decoder) ok: VecDeque<bool>,
    pub(in crate::media::decoder) then: bool,
}

impl<F> Seeks<F> {
    /// Whether the next seek goes.
    fn goes(&mut self) -> Result<(), ffmpeg::Error> {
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
