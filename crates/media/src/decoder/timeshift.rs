//! Records a live stream while it plays.
//!
//! The recording makes it possible to go back, and to pause without losing the
//! connection to the server. A separate thread writes the packets of the
//! stream to a file. When the file is full, new packets replace the oldest
//! ones. The demux thread reads the packets from this file.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use ffmpeg::Packet;
use ffmpeg::codec::packet::Flags;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::StreamSetup;
use parking_lot::{Condvar, Mutex};

use super::AV_TIME_BASE;
use super::demux::{Feed, Landing, READ_AGAIN_WAIT, packet_time, read_to};
use super::hooks::{Count, Counting as _, Unhooked, changed};

/// How far apart the keyframes kept of a stream other than a picture are,
/// at least, in seconds: each of a sound's packets is one.
const KEY_SPACING: f64 = 1.0;
/// How far apart a picture's keyframes kept are, at least, in seconds: as
/// near as a seek needs, a stream of keyframes alone kept no closer.
const PICTURE_KEY_SPACING: f64 = 0.1;
/// The most keyframes kept, the oldest given up for the newest: about 24
/// MB of them, however small the packets, or their times made up.
pub(super) const MAX_KEYS: usize = 1 << 20;
/// How much less than a spacing two keyframes' times may be apart and be
/// taken as that far: a time base's ticks, as seconds, come to a hair
/// more or less.
const TIME_SLACK: f64 = 1e-6;
/// How long a read that has caught up with the recording waits for more
/// before it looks whether to give up.
const WAIT_FOR_MORE: Duration = Duration::from_millis(25);
/// A packet's record: its length, all told, its stream, its times (pts,
/// dts, duration), its flags, its data's length and its side data's count,
/// then its data, then each side data's kind, length and bytes. A length of
/// 0 ends the lap, as does room for less than a length; it's written as
/// long as a header, or to the lap's end, so it reads as one.
const HEADER: usize = 44;
const SIDE_HEADER: usize = 8;
const LENGTH: usize = 4;
/// A time a packet hasn't, as FFmpeg writes it.
const NO_TIME: i64 = i64::MIN;

/// A stream, as the recording keeps its keyframes: its time base, and
/// whether it's a picture, whose keyframes are kept nearer together.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stream {
    pub(super) time_base: f64,
    pub(super) picture: bool,
}

impl Stream {
    /// The time of `packet`, one of this stream's, if it's a keyframe to
    /// keep: a picture's `PICTURE_KEY_SPACING` from the last kept, the
    /// others' `KEY_SPACING`. That one's time is in `noted`, and then its own.
    pub(super) fn keeps(&self, packet: &Packet, noted: &mut Option<f64>) -> Option<f64> {
        let time = packet_time(packet, self.time_base).filter(|_| packet.is_key())?;
        let spacing = if self.picture {
            PICTURE_KEY_SPACING
        } else {
            KEY_SPACING
        };
        if noted.is_some_and(|last| (time - last).abs() < spacing - TIME_SLACK) {
            return None;
        }
        *noted = Some(time);
        Some(time)
    }
}

/// A keyframe kept: where its record starts, its stream, and its time in
/// seconds.
#[derive(Clone, Copy, Debug)]
pub(super) struct Key {
    pub(super) at: u64,
    pub(super) stream: usize,
    pub(super) time: f64,
}

/// What the recording keeps, at places counted from its start, laps and
/// all: the oldest record's and the next's.
struct Kept {
    start: u64,
    end: u64,
    keys: VecDeque<Key>,
    /// The time of the last keyframe kept of each stream.
    noted: Vec<Option<f64>>,
    /// Why it ended, once it has.
    ended: Option<ffmpeg::Error>,
    /// How many times a read has waited for more, for tests.
    waits: Count,
}

struct Timeshift {
    file: File,
    capacity: u64,
    streams: Vec<Stream>,
    /// The stream a seek goes by: the picture's, else the sound's.
    by: usize,
    kept: Mutex<Kept>,
    /// Rung as a packet is kept, and as the recording ends.
    more: Condvar,
}

/// Records a live stream: the recording's only writer.
pub(super) struct Recorder {
    shift: Arc<Timeshift>,
    /// A record, put together to be written at once.
    record: Vec<u8>,
}

/// Reads a recording back, from its start.
pub(super) struct Reader {
    shift: Arc<Timeshift>,
    at: u64,
    /// Whether a read waiting for more should give up.
    stop: Box<dyn Fn() -> bool + Send>,
    /// A record's side data.
    side: Vec<u8>,
}

/// A live stream's recording, for a part of it to be read while it plays. It
/// doesn't keep the recording going.
#[derive(Clone)]
pub struct Recording {
    shift: Weak<Timeshift>,
    streams: Arc<[StreamSetup]>,
}

/// What a recording has from a keyframe on, as far as it had come when it was
/// asked for.
pub(super) struct Past {
    reader: Reader,
    end: u64,
}

/// Why a part of a recording can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unread {
    /// The stream isn't recorded any more.
    Over,
    /// The recording gave its start up for newer packets.
    Overwritten,
    /// The file it's in can't be read, or has something else in it.
    Failed(ffmpeg::Error),
}

/// The folder recordings go in: Plays' in the cache folder, or the tests'
/// in the temp folder.
fn folder() -> PathBuf {
    let plays = if cfg!(any(test, feature = "testing")) {
        std::env::temp_dir().join("plays-tests")
    } else {
        dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("plays")
    };
    plays.join("timeshift")
}

/// A new file to read and write that no folder lists, so it is gone once it is
/// closed, however the app ends.
///
/// # Errors
///
/// Returns an error if the file cannot be made.
pub fn unlisted_file() -> io::Result<File> {
    unlisted_in(&folder())
}

fn unlisted_in(folder: &Path) -> io::Result<File> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(folder)?;
    let name = format!(
        "{}-{}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    );
    let path = folder.join(name);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    fs::remove_file(&path)?;
    Ok(file)
}

/// A recording of `streams` up to `capacity` bytes in a file of its own,
/// never left behind: it's gone from its folder once open. Seeks go by
/// stream `by`.
pub(super) fn record(streams: Vec<Stream>, by: usize, capacity: u64) -> io::Result<Recorder> {
    record_in(&folder(), capacity, streams, by)
}

fn record_in(
    folder: &Path,
    capacity: u64,
    streams: Vec<Stream>,
    by: usize,
) -> io::Result<Recorder> {
    assert!(capacity >= HEADER as u64, "a recording of {capacity} bytes");
    let file = unlisted_in(folder)?;
    let noted = vec![None; streams.len()];
    Ok(Recorder {
        shift: Arc::new(Timeshift {
            file,
            capacity,
            streams,
            by,
            kept: Mutex::new(Kept {
                start: 0,
                end: 0,
                keys: VecDeque::new(),
                noted,
                ended: None,
                waits: Count::default(),
            }),
            more: Condvar::new(),
        }),
        record: Vec::new(),
    })
}

/// Read `input` into `recorder` till it ends, nothing reads the recording
/// any more, or `stopped` says to stop.
pub(super) fn keep(
    mut input: Input,
    recorder: &mut Recorder,
    stopped: impl Fn() -> bool,
    name: &str,
) {
    while !recorder.unread() {
        let mut packet = Packet::empty();
        match packet.read(&mut input) {
            Ok(()) => match recorder.record(&packet) {
                Ok(true) => {}
                Ok(false) => log::warn!(
                    "{name}: a packet of {} bytes is more than is kept of it, so it's left out",
                    packet.size()
                ),
                Err(err) => {
                    log::warn!("{name}: it can't be recorded, so it ends here: {err}");
                    let errno = err.raw_os_error().unwrap_or(libc::EIO);
                    recorder.end(ffmpeg::Error::Other { errno });
                    return;
                }
            },
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                thread::sleep(READ_AGAIN_WAIT);
            }
            Err(_) if stopped() => return,
            Err(err) => {
                recorder.end(err);
                return;
            }
        }
    }
}

impl Recorder {
    /// Keep `packet`, giving up the oldest for room; whether it was kept:
    /// not one bigger than the whole recording, or than a record says.
    pub(super) fn record(&mut self, packet: &Packet) -> io::Result<bool> {
        let shift = &*self.shift;
        let data = packet.data().unwrap_or_default();
        let length = HEADER
            + data.len()
            + ffmpeg_safe::packet_side_data(packet)
                .map(|(_, bytes)| SIDE_HEADER + bytes.len())
                .sum::<usize>();
        if length as u64 > shift.capacity || u32::try_from(length).is_err() {
            return Ok(false);
        }
        put_together(&mut self.record, packet, data, length);

        let (start, end) = {
            let kept = shift.kept.lock();
            (kept.start, kept.end)
        };
        let room = shift.capacity - end % shift.capacity;
        let at = if length as u64 <= room {
            end
        } else {
            end + room
        };
        let new_end = at + length as u64;
        let mut oldest = start;
        while oldest < end && new_end - oldest > shift.capacity {
            oldest = shift.next(oldest)?;
        }
        if oldest >= end {
            oldest = at;
        }
        {
            let mut kept = shift.kept.lock();
            kept.start = oldest;
            while kept.keys.front().is_some_and(|key| key.at < oldest) {
                kept.keys.pop_front();
            }
        }
        if at > end && room >= LENGTH as u64 {
            // As much as a read of a header there reads.
            let pad = &[0; HEADER][..HEADER.min(room as usize)];
            shift.file.write_all_at(pad, end % shift.capacity)?;
        }
        shift.file.write_all_at(&self.record, at % shift.capacity)?;

        let mut kept = shift.kept.lock();
        kept.end = new_end;
        shift.note(&mut kept, packet, at);
        drop(kept);
        shift.more.notify_all();
        Ok(true)
    }

    /// The recording has ended, for `why`: a read at its end has it.
    pub(super) fn end(&self, why: ffmpeg::Error) {
        self.shift.kept.lock().ended = Some(why);
        self.shift.more.notify_all();
    }

    /// Whether nothing reads the recording any more.
    fn unread(&self) -> bool {
        Arc::strong_count(&self.shift) == 1
    }

    /// The recording, of `streams`, for parts of it to be read.
    pub(super) fn recording(&self, streams: Vec<StreamSetup>) -> Recording {
        Recording {
            shift: Arc::downgrade(&self.shift),
            streams: streams.into(),
        }
    }

    /// A reader of the recording from its start, or from its oldest
    /// keyframe where that's given up, whose read waiting for more gives
    /// up as `stop` says to.
    pub(super) fn reader(&self, stop: impl Fn() -> bool + Send + 'static) -> Reader {
        Reader {
            shift: self.shift.clone(),
            at: 0,
            stop: Box::new(stop),
            side: Vec::new(),
        }
    }
}

impl Recording {
    /// The streams it has, as they were when it began.
    pub(super) fn streams(&self) -> &[StreamSetup] {
        &self.streams
    }

    /// What it has from the last keyframe at or before `early`, or else from
    /// its oldest at or before `from`, both in seconds of the stream's
    /// timeline. One that still has its start is read from there, if it has
    /// no such keyframe.
    pub(super) fn past(&self, early: f64, from: f64) -> Result<Past, Unread> {
        let shift = self.shift.upgrade().ok_or(Unread::Over)?;
        let (at, end) = {
            let kept = shift.kept.lock();
            let keys = || kept.keys.iter().filter(|key| key.stream == shift.by);
            let key = (keys().rev())
                .find(|key| key.time <= early)
                .or_else(|| keys().next().filter(|key| key.time <= from));
            let at = match key {
                Some(key) => key.at,
                None if kept.start == 0 => 0,
                None => return Err(Unread::Overwritten),
            };
            (at, kept.end)
        };
        let reader = Reader {
            shift,
            at,
            stop: Box::new(|| false),
            side: Vec::new(),
        };
        Ok(Past { reader, end })
    }
}

impl Past {
    /// The next packet, or `None` after the last.
    pub(super) fn read(&mut self) -> Result<Option<Packet>, Unread> {
        while self.reader.at < self.end {
            let at = self.reader.at;
            let packet = self.reader.packet(at, self.end).map_err(Unread::Failed)?;
            if !self.reader.kept(at) {
                return Err(Unread::Overwritten);
            }
            if packet.is_some() {
                return Ok(packet);
            }
        }
        Ok(None)
    }
}

/// `packet`'s record, `length` bytes long, in `record`.
fn put_together(record: &mut Vec<u8>, packet: &Packet, data: &[u8], length: usize) {
    record.clear();
    let sides = ffmpeg_safe::packet_side_data(packet).count();
    // Each fits: the record's length fits a `u32`, and so does each part
    // of it.
    for word in [length, packet.stream()] {
        record.extend_from_slice(&(word as u32).to_le_bytes());
    }
    for time in [packet.pts(), packet.dts()] {
        record.extend_from_slice(&time.unwrap_or(NO_TIME).to_le_bytes());
    }
    record.extend_from_slice(&packet.duration().to_le_bytes());
    record.extend_from_slice(&packet.flags().bits().to_le_bytes());
    for word in [data.len(), sides] {
        record.extend_from_slice(&(word as u32).to_le_bytes());
    }
    record.extend_from_slice(data);
    for (kind, bytes) in ffmpeg_safe::packet_side_data(packet) {
        record.extend_from_slice(&kind.to_le_bytes());
        record.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        record.extend_from_slice(bytes);
    }
    debug_assert_eq!(record.len(), length);
}

impl Drop for Recorder {
    /// Whatever stopped it, it ends.
    fn drop(&mut self) {
        let ended = self.shift.kept.lock().ended;
        self.end(ended.unwrap_or(ffmpeg::Error::Eof));
    }
}

impl Timeshift {
    /// Where the record after the one at `at` starts.
    fn next(&self, at: u64) -> io::Result<u64> {
        let room = self.capacity - at % self.capacity;
        if room < LENGTH as u64 {
            return Ok(at + room);
        }
        let mut length = [0; LENGTH];
        self.file.read_exact_at(&mut length, at % self.capacity)?;
        Ok(match u32::from_le_bytes(length) {
            0 => at + room,
            length => at + u64::from(length),
        })
    }

    /// Keep `packet`'s place, `at`, if it's a keyframe to keep
    /// (`Stream::keeps`), and no more than the most its hooks keep,
    /// `MAX_KEYS`, in all.
    fn note(&self, kept: &mut Kept, packet: &Packet, at: u64) {
        let index = packet.stream();
        let (Some(stream), Some(noted)) = (self.streams.get(index), kept.noted.get_mut(index))
        else {
            return;
        };
        if let Some(time) = stream.keeps(packet, noted) {
            if kept.keys.len() >= Hooked::most_keys() {
                kept.keys.pop_front();
            }
            kept.keys.push_back(Key {
                at,
                stream: index,
                time,
            });
        }
    }
}

impl Reader {
    /// Whether the record at `at` is still kept, as it was read.
    fn kept(&self, at: u64) -> bool {
        self.shift.kept.lock().start <= at
    }

    /// Where the reading goes on from, having fallen behind what's kept:
    /// the oldest keyframe of the stream seeks go by.
    fn caught_up(&self, kept: &Kept) -> u64 {
        log::warn!("the recording was overwritten before it was read; it plays on from its oldest");
        kept.keys
            .iter()
            .find(|key| key.stream == self.shift.by)
            .map_or(kept.start, |key| key.at)
    }

    /// The record at `at`, read whole; `None` if it was overwritten as it
    /// was read.
    fn packet(&mut self, at: u64, end: u64) -> Result<Option<Packet>, ffmpeg::Error> {
        let shift = &*self.shift;
        let place = at % shift.capacity;
        let room = shift.capacity - place;
        if room < LENGTH as u64 {
            self.at = at + room;
            return Ok(None);
        }
        let mut header = [0; HEADER];
        let wanted = HEADER.min(usize::try_from(room).unwrap_or(HEADER));
        shift
            .file
            .read_exact_at(&mut header[..wanted], place)
            .map_err(io_error)?;
        if !self.kept(at) {
            return Ok(None);
        }
        let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let long = |at: usize| i64::from_le_bytes(header[at..at + 8].try_into().unwrap());
        let length = word(0);
        if length == 0 {
            self.at = at + room;
            return Ok(None);
        }
        let data = word(36) as usize;
        let sides = word(40);
        let length = u64::from(length);
        // A header cut short by the lap's end is longer than the room.
        if length > room || at + length > end || (HEADER + data) as u64 > length {
            return Err(ffmpeg::Error::InvalidData);
        }
        let mut packet = Packet::new(data);
        if let Some(bytes) = packet.data_mut() {
            shift
                .file
                .read_exact_at(bytes, place + HEADER as u64)
                .map_err(io_error)?;
        }
        let side = length as usize - HEADER - data;
        self.side.resize(side, 0);
        if side > 0 {
            shift
                .file
                .read_exact_at(&mut self.side, place + (HEADER + data) as u64)
                .map_err(io_error)?;
        }
        if !self.kept(at) {
            return Ok(None);
        }
        let time = |raw: i64| (raw != NO_TIME).then_some(raw);
        packet.set_stream(word(4) as usize);
        packet.set_pts(time(long(8)));
        packet.set_dts(time(long(16)));
        packet.set_duration(long(24));
        packet.set_flags(Flags::from_bits_truncate(word(32) as i32));
        let mut rest = &self.side[..];
        for _ in 0..sides {
            let (Some(head), tail) = (rest.get(..SIDE_HEADER), rest.get(SIDE_HEADER..)) else {
                return Err(ffmpeg::Error::InvalidData);
            };
            let kind = u32::from_le_bytes(head[..4].try_into().unwrap());
            let size = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
            let Some(bytes) = tail.and_then(|tail| tail.get(..size)) else {
                return Err(ffmpeg::Error::InvalidData);
            };
            ffmpeg_safe::add_packet_side_data(&mut packet, kind, bytes);
            rest = &rest[SIDE_HEADER + size..];
        }
        self.at = at + length;
        Ok(Some(packet))
    }

    /// Read from the last keyframe kept that `pick` picks of stream `by`,
    /// or of the one seeks go by; with none, from its oldest, or with none
    /// of its, from the oldest record.
    fn go_to(&mut self, by: Option<usize>, pick: impl Fn(&Key) -> bool) {
        let by = by.unwrap_or(self.shift.by);
        let kept = self.shift.kept.lock();
        let mut of_stream = kept.keys.iter().filter(|key| key.stream == by);
        self.at = of_stream
            .clone()
            .rev()
            .find(|key| pick(key))
            .or_else(|| of_stream.next())
            .map_or(kept.start, |key| key.at);
    }
}

fn io_error(err: io::Error) -> ffmpeg::Error {
    ffmpeg::Error::Other {
        errno: err.raw_os_error().unwrap_or(libc::EIO),
    }
}

impl Feed for Reader {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        loop {
            let end = {
                let mut kept = self.shift.kept.lock();
                loop {
                    if (self.stop)() {
                        return Err(ffmpeg::Error::Exit);
                    }
                    if self.at < kept.start {
                        self.at = self.caught_up(&kept);
                    }
                    if self.at < kept.end {
                        break kept.end;
                    }
                    if let Some(why) = kept.ended {
                        return Err(why);
                    }
                    kept.waits.up();
                    changed();
                    self.shift.more.wait_for(&mut kept, WAIT_FOR_MORE);
                }
            };
            if let Some(packet) = self.packet(self.at, end)? {
                return Ok(packet);
            }
        }
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        let seconds = target as f64 / AV_TIME_BASE;
        self.go_to(by, |key| key.time <= seconds);
        Ok(())
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        let seconds = target as f64 / AV_TIME_BASE;
        let kept = self.shift.kept.lock();
        let after = kept
            .keys
            .iter()
            .find(|key| key.stream == self.shift.by && key.time >= seconds);
        self.at = after.ok_or(ffmpeg::Error::Eof)?.at;
        Ok(())
    }

    fn ends_before(&self, _index: usize, _seconds: f64) -> bool {
        false
    }

    /// From its newest keyframe of the `first` stream (index, time base).
    fn go_live(&mut self, first: Option<(usize, f64)>, _name: &str) -> Landing {
        let Some(first) = first else {
            self.at = self.shift.kept.lock().end;
            return Landing::default();
        };
        {
            let kept = self.shift.kept.lock();
            self.at = kept
                .keys
                .iter()
                .rev()
                .find(|key| key.stream == first.0)
                .map_or(kept.end, |key| key.at);
        }
        read_to(|| self.read(), first, true)
    }
}

/// The hooks a recording calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type Hooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// How many keyframes a test has a recording keep.
trait Hooks {
    /// The most kept: `MAX_KEYS`.
    fn most_keys() -> usize {
        MAX_KEYS
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/timeshift_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/timeshift.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/timeshift_properties.rs"]
mod properties;
