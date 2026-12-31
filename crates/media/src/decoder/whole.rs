//! Reads a file on the network whose server sends it only whole.
//!
//! Without byte ranges, FFmpeg cannot go back in the file. Some of its formats
//! do not say so, and read on from where they are. This reader notes the
//! keyframes that it reads, and keeps the newest packets in memory, so that a
//! seek near the playhead needs no server. For an older place, it opens the
//! file again and reads on to it.

use std::collections::VecDeque;
use std::thread;

use ffmpeg::Packet;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;

use super::AV_TIME_BASE;
use super::demux::{
    Feed, Landing, MAX_DAMAGED, READ_AGAIN_WAIT, ends_before, packet_time, same_streams,
};
use super::timeshift::{Key, MAX_KEYS, Stream};

/// The most bytes of packets kept: what a stream is read ahead, and as much
/// behind the playhead.
const MAX_KEPT: usize = 96 * 1024 * 1024;
/// What a packet kept takes beside its data, about: many are smaller.
const PACKET_COST: usize = 256;

/// The file, its packets counted from its start: the same each time it's
/// opened.
pub(super) struct Whole<F, S> {
    input: Input,
    reopen: F,
    /// Whether a seek under way should give up, as for a newer one.
    stop: S,
    streams: Vec<Stream>,
    /// The stream a seek goes by: the picture's, else the sound's.
    by: usize,
    /// The packets kept, the oldest of them the file's packet `first`.
    kept: VecDeque<Packet>,
    first: usize,
    bytes: usize,
    max_kept: usize,
    /// The packet to read next.
    at: usize,
    /// The keyframes of what has been read, in the file's order.
    keys: Vec<Key>,
    /// The time of the last keyframe noted of each stream.
    noted: Vec<Option<f64>>,
    /// The latest time read of each stream.
    latest: Vec<f64>,
    /// How many packets have been looked at for these.
    seen: usize,
    /// Whether these are of the whole file.
    seen_all: bool,
    /// Whether the input gives no more, though its file has.
    broken: bool,
}

impl<F, S> Whole<F, S>
where
    F: Fn() -> anyhow::Result<Input>,
    S: Fn() -> bool,
{
    /// The file of `input`, none of its packets read, opened again with
    /// `reopen`. A seek goes by its stream `by`, and gives up when `stop`
    /// says so.
    pub(super) fn new(
        input: Input,
        reopen: F,
        stop: S,
        (streams, by): (Vec<Stream>, usize),
    ) -> Self {
        Self {
            input,
            reopen,
            stop,
            by,
            kept: VecDeque::new(),
            first: 0,
            bytes: 0,
            max_kept: MAX_KEPT,
            at: 0,
            keys: Vec::new(),
            noted: vec![None; streams.len()],
            latest: vec![f64::NEG_INFINITY; streams.len()],
            seen: 0,
            seen_all: false,
            broken: false,
            streams,
        }
    }

    /// The packet the input gives next.
    fn end(&self) -> usize {
        self.first + self.kept.len()
    }

    /// Read the input's next packet, and keep it. The oldest kept go for it,
    /// but not the one to read next, nor those after it.
    fn pull(&mut self) -> Result<(), ffmpeg::Error> {
        let packet = ffmpeg_safe::read_packet(&mut self.input).inspect_err(|err| match err {
            ffmpeg::Error::Eof => self.seen_all = true,
            ffmpeg::Error::InvalidData => {}
            err if is_early(err) => {}
            _ => self.broken = true,
        })?;
        self.note(&packet);
        self.bytes += packet.size() + PACKET_COST;
        self.kept.push_back(packet);
        while self.bytes > self.max_kept && self.first < self.at {
            let Some(oldest) = self.kept.pop_front() else {
                break;
            };
            self.bytes -= oldest.size() + PACKET_COST;
            self.first += 1;
        }
        Ok(())
    }

    /// Note when the packet that the input gave is, unless it was given
    /// before.
    fn note(&mut self, packet: &Packet) {
        let (at, index) = (self.end(), packet.stream());
        if at < self.seen {
            return;
        }
        self.seen = at + 1;
        let Some(stream) = self.streams.get(index) else {
            return;
        };
        if let Some(time) = packet_time(packet, stream.time_base) {
            self.latest[index] = self.latest[index].max(time);
        }
        if let Some(time) = stream.keeps(packet, &mut self.noted[index])
            && self.keys.len() < MAX_KEYS
        {
            self.keys.push(Key {
                at: at as u64,
                stream: index,
                time,
            });
        }
    }

    /// Open the file again, to read it from its start.
    fn restart(&mut self) -> Result<(), ffmpeg::Error> {
        let again = (self.reopen)().map_err(|err| {
            log::warn!("the file won't open again: {err:#}");
            err.downcast().unwrap_or(ffmpeg::Error::StreamNotFound)
        })?;
        if !same_streams(&self.input, &again) {
            log::warn!("the server has another file there now");
            return Err(ffmpeg::Error::StreamNotFound);
        }
        self.input = again;
        self.kept.clear();
        (self.first, self.bytes, self.at) = (0, 0, 0);
        self.broken = false;
        Ok(())
    }

    /// Read on for a seek until `done`, or to the end of the file. Nothing
    /// before is to be read next any more.
    fn read_until(&mut self, done: impl Fn(&Self) -> bool) -> Result<(), ffmpeg::Error> {
        let mut damaged = 0;
        while !done(self) {
            if (self.stop)() {
                return Err(ffmpeg::Error::Exit);
            }
            self.at = self.end();
            match self.pull() {
                Ok(()) => damaged = 0,
                Err(ffmpeg::Error::Eof) => break,
                Err(err) if is_early(&err) => thread::sleep(READ_AGAIN_WAIT),
                Err(ffmpeg::Error::InvalidData) if damaged < MAX_DAMAGED => damaged += 1,
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// Read on until what has been read of the file is `enough`, or all of
    /// it has been.
    fn see(&mut self, enough: impl Fn(&Self) -> bool) -> Result<(), ffmpeg::Error> {
        if self.seen_all || enough(self) {
            return Ok(());
        }
        if self.broken {
            self.restart()?;
        }
        self.read_until(enough)
    }

    /// Read next from the packet `at`, which has been read before, if not
    /// since the file was opened again.
    fn go_to(&mut self, at: usize) -> Result<(), ffmpeg::Error> {
        if at < self.first || (at >= self.end() && self.broken) {
            self.restart()?;
        }
        self.read_until(|whole| whole.end() > at)?;
        if self.end() <= at {
            // The server has less of it now.
            return Err(ffmpeg::Error::Eof);
        }
        self.at = at;
        Ok(())
    }

    /// The keyframes noted of the stream `by`, from the last on.
    fn keys_of(&self, by: usize) -> impl Iterator<Item = &Key> {
        self.keys.iter().rev().filter(move |key| key.stream == by)
    }
}

/// Whether a read that ended with `err` only has nothing yet.
fn is_early(err: &ffmpeg::Error) -> bool {
    matches!(err, ffmpeg::Error::Other { errno } if *errno == ffmpeg::util::error::EAGAIN)
}

impl<F, S> Feed for Whole<F, S>
where
    F: Fn() -> anyhow::Result<Input>,
    S: Fn() -> bool,
{
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        if self.at == self.end() {
            if self.broken {
                // Said before, and sought since: it goes on if it can.
                self.go_to(self.at)?;
            } else {
                self.pull()?;
            }
        }
        let packet = self.kept[self.at - self.first].clone();
        self.at += 1;
        Ok(packet)
    }

    /// With no keyframe before `target`, to the file's start.
    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        let (seconds, by) = (target as f64 / AV_TIME_BASE, by.unwrap_or(self.by));
        // A keyframe read after one past it is past it too.
        self.see(|whole| whole.latest[by] > seconds)?;
        let before = self.keys_of(by).find(|key| key.time <= seconds);
        self.go_to(before.map_or(0, |key| key.at as usize))
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        let (seconds, by) = (target as f64 / AV_TIME_BASE, self.by);
        let is_after = move |key: &&Key| key.time >= seconds;
        self.see(|whole| whole.keys_of(by).next().is_some_and(|key| is_after(&key)))?;
        let after = self.keys_of(by).take_while(is_after).last();
        let at = after.ok_or(ffmpeg::Error::Eof)?.at;
        self.go_to(at as usize)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        ends_before(&self.input, index, seconds)
    }

    /// It has no live edge.
    fn go_live(&mut self, _first: Option<(usize, f64)>, _name: &str) -> Landing {
        Landing::default()
    }
}

#[cfg(test)]
#[path = "tests/whole.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/whole_properties.rs"]
mod properties;
