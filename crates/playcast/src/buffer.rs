//! The fetched media that a device keeps for its decoder.
//!
//! The buffer holds the segments of an HLS stream, sorted by time, or the
//! bytes of a file, sorted by position. It also holds the cues of the
//! subtitles. The loader adds what it fetched, and removes what is far behind
//! the playback position.
//!
//! The decoder reads the buffer on its own thread, and waits for data that is
//! not there yet. If it needs bytes of a file that are missing, the buffer
//! records their position, so that the loader fetches them first. The buffer
//! also records how far the decoder decoded and read, which the loader uses.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// A fetched segment of an HLS stream.
#[derive(Debug)]
pub struct Segment {
    /// The name of the segment, as the window shows it.
    pub name: String,
    /// The index of the version that the segment belongs to.
    pub version: usize,
    /// The start time of the segment in the stream, in seconds.
    pub start: f64,
    /// The duration in seconds.
    pub duration: f64,
    /// The init segment of the version, or `None` if the version has none. An
    /// init segment holds the data that the decoder needs before the first
    /// media segment.
    pub init: Option<Arc<Vec<u8>>>,
    /// The bytes of the segment, without the init segment.
    pub bytes: Vec<u8>,
    /// Whether this is the last segment of a stream that ended.
    ///
    /// The decoder then outputs all its pictures at the end of the segment,
    /// because no other segment follows.
    pub last: bool,
}

impl Segment {
    /// Returns the end time of the segment in the stream, in seconds.
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    /// Returns the bytes to decode: the init segment, then the segment.
    pub fn whole(&self) -> Vec<u8> {
        let mut whole = self
            .init
            .as_ref()
            .map_or_else(Vec::new, |init| init.to_vec());
        whole.extend_from_slice(&self.bytes);
        whole
    }
}

/// The properties of a file, known after its first fetch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct File {
    /// The length in bytes, or `None` if the server does not report it.
    pub whole: Option<u64>,
    /// Whether the file is fetched in ranges. If it is `false`, the file is
    /// read as one stream.
    pub ranged: bool,
}

/// The kind of media in a buffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The segments of an HLS stream.
    Segments,
    /// A file, or one continuous stream.
    File(File),
}

/// The result of a read from a file.
#[derive(PartialEq, Eq, Debug)]
pub enum Read {
    /// The number of bytes read.
    Bytes(usize),
    /// The end of the file.
    End,
    /// No bytes, because of a seek or a stop during the read.
    Interrupted,
}

/// The last seek of a buffer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sought {
    /// The number of seeks so far, including this one.
    pub seeks: u64,
    /// The position of the seek, in seconds.
    pub to: f64,
}

/// How many of the decoder's reads tell where it reads: some files keep
/// their sound far from their pictures, and it reads both by turns.
const RECENT: usize = 64;

/// A position in a decoded file.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Place {
    /// The time that the decoder reached, in seconds.
    pub time: f64,
    /// The byte position where the last read of the decoder ended.
    pub byte: u64,
}

/// How far the media is decoded since the last seek.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Decoded {
    /// Not known, because no decoder runs or the decoder has no output here.
    #[default]
    Unknown,
    /// Nothing yet. The decoder still has to output the first picture, or the
    /// first sound if there is no video.
    Nothing,
    /// Decoded up to this position.
    To(Place),
}

#[derive(Default)]
struct Kept {
    kind: Option<Kind>,
    /// By where they start, in microseconds.
    by_start: BTreeMap<i64, Arc<Segment>>,
    /// A file's bytes, by where each run of them starts; none touching.
    bytes: BTreeMap<u64, VecDeque<u8>>,
    stage: Stage,
    /// How long a file lasts, as its decoder found.
    duration: Option<f64>,
    /// Where the decoder waits to read a file.
    wanted: Option<u64>,
    /// How far a decoder decodes it, where one does, and where its last
    /// read of a file ended.
    decoded: Option<Decoded>,
    read_to: u64,
    /// Where its last reads started, `RECENT` at most, since the last seek.
    recent: VecDeque<u64>,
    /// The cues' WebVTT, by their index in the subtitles' playlist.
    cues: BTreeMap<usize, Arc<str>>,
    sought: Option<Sought>,
}

/// Whether more comes to keep.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Coming,
    /// What came was a stream, which ended.
    Ended,
    /// What plays was stopped: nothing is waited for.
    Stopped,
}

/// Told of a seek, a stop, what the decoder wants, and once it gives.
type Told = Box<dyn Fn() + Send + Sync>;

/// The buffer that the loader and the decoder of a device share.
#[derive(Default)]
pub struct Buffer {
    kept: Mutex<Kept>,
    came: Condvar,
    told: Mutex<Vec<Told>>,
}

/// A time as a key: microseconds.
fn key(seconds: f64) -> i64 {
    (seconds * 1e6).round() as i64
}

/// How near a segment's start is to where it's read to be taken as there.
const NEAR: f64 = 1e-3;

impl Buffer {
    /// Creates an empty buffer.
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change what's kept and wake whoever waits for it.
    fn change<T>(&self, change: impl FnOnce(&mut Kept) -> T) -> T {
        let changed = change(&mut self.kept());
        self.came.notify_all();
        changed
    }

    /// Adds a callback that runs when the state of the buffer changes.
    ///
    /// The callback runs after these changes:
    ///
    /// - a seek or a stop
    /// - a change of the position that the decoder waits for
    /// - the first output of the decoder after a seek, or the news that there
    ///   is none
    /// - a new duration
    /// - the start or the end of a decoder
    ///
    /// The callback must not call this method, because the list of callbacks
    /// is locked while it runs.
    pub fn on_change(&self, told: Told) {
        self.told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(told);
    }

    /// Tell whoever wants to be told: with what's kept not held, as they
    /// may read it.
    fn tell(&self) {
        for told in self
            .told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            told();
        }
    }

    /// Adds a fetched segment, and wakes the threads that wait for one.
    pub fn put_segment(&self, segment: Segment) {
        self.change(|kept| {
            kept.kind.get_or_insert(Kind::Segments);
            kept.by_start.insert(key(segment.start), Arc::new(segment));
        });
    }

    /// Records that the media is the file `file`.
    pub fn found_file(&self, file: File) {
        self.change(|kept| kept.kind = Some(Kind::File(file)));
    }

    /// Adds fetched bytes of a file. `from` is the position of the first byte.
    ///
    /// Bytes that are already in the buffer at the same position are replaced.
    pub fn put_bytes(&self, from: u64, piece: &[u8]) {
        if piece.is_empty() {
            return;
        }
        self.change(|kept| {
            // Written on the end of a run it overlaps or touches before it,
            // where that is: a stream comes in thousands of pieces, too many
            // to copy what's kept for each.
            let before = (kept.bytes.range(..=from).next_back())
                .filter(|(at, run)| *at + run.len() as u64 >= from)
                .map(|(&at, _)| at);
            let start = before.unwrap_or(from);
            let mut run = kept.bytes.remove(&start).unwrap_or_default();
            let over = usize::try_from(from - start).unwrap_or(usize::MAX);
            let both = (run.len() - over).min(piece.len());
            for (kept, came) in run.range_mut(over..over + both).zip(piece) {
                *kept = *came;
            }
            run.extend(&piece[both..]);
            // Runs it overlaps or touches after.
            let end = start + run.len() as u64;
            let after: Vec<u64> = kept
                .bytes
                .range(start + 1..=end)
                .map(|(&at, _)| at)
                .collect();
            for at in after {
                let mut next = kept.bytes.remove(&at).unwrap_or_default();
                let past = at + next.len() as u64;
                if past > end {
                    let skip = usize::try_from(end - at).unwrap_or(usize::MAX);
                    next.drain(..skip);
                    run.append(&mut next);
                }
            }
            kept.bytes.insert(start, run);
            if kept
                .wanted
                .is_some_and(|wanted| start <= wanted && wanted < start + kept_len(kept, start))
            {
                kept.wanted = None;
            }
        });
    }

    /// Records that the stream ended, so that a read at its end does not wait
    /// for more.
    pub fn stream_ended(&self) {
        self.change(|kept| {
            if kept.stage == Stage::Coming {
                kept.stage = Stage::Ended;
            }
        });
    }

    /// Adds the WebVTT text of the subtitle segment `index`.
    pub fn put_cues(&self, index: usize, text: &str) {
        self.change(|kept| {
            kept.cues.insert(index, text.into());
        });
    }

    /// Returns the WebVTT texts of the fetched subtitle segments, in the order
    /// of their playlist.
    pub fn cues(&self) -> Vec<Arc<str>> {
        self.kept().cues.values().cloned().collect()
    }

    /// Removes the segments that end at or before `time`, and the bytes of a
    /// file before `byte`.
    ///
    /// `time` is in seconds. The bytes from the earliest recent read of the
    /// decoder on are kept, even if they are before `byte`.
    pub fn forget_before(&self, time: f64, byte: u64) {
        let mut kept = self.kept();
        let byte = kept.recent.iter().copied().fold(byte, u64::min);
        kept.by_start.retain(|_, segment| segment.end() > time);
        let runs: Vec<u64> = kept.bytes.range(..byte).map(|(&at, _)| at).collect();
        for at in runs {
            let Some(mut run) = kept.bytes.remove(&at) else {
                continue;
            };
            let end = at + run.len() as u64;
            if end > byte {
                // What's kept isn't copied: it's let go of a piece at a
                // time, as what plays plays on.
                run.drain(..usize::try_from(byte - at).unwrap_or(usize::MAX));
                kept.bytes.insert(byte, run);
            }
        }
    }

    /// Returns the byte ranges of the file in the buffer, and how far it is
    /// decoded.
    ///
    /// Each range is a start and an exclusive end. The ranges are in order.
    pub fn runs(&self) -> (Vec<(u64, u64)>, Decoded) {
        let kept = self.kept();
        let runs = (kept.bytes.iter())
            .map(|(&at, run)| (at, at + run.len() as u64))
            .collect();
        (runs, kept.decoded.unwrap_or_default())
    }

    /// Sets whether a decoder decodes this buffer.
    ///
    /// With `true`, [`Buffer::decoded`] returns [`Decoded::Nothing`] until the
    /// decoder has output. With `false`, it returns [`Decoded::Unknown`].
    pub fn set_decodes(&self, decodes: bool) {
        {
            let mut kept = self.kept();
            kept.decoded = decodes.then_some(Decoded::Nothing);
        }
        self.tell();
    }

    /// Returns how far the media is decoded since the last seek.
    pub fn decoded(&self) -> Decoded {
        self.kept().decoded.unwrap_or_default()
    }

    /// Records that the decoder has output up to `time`, in seconds.
    ///
    /// `seeks` is the seek count that the decoder works for. If a newer seek
    /// exists, the call has no effect.
    pub fn set_decoded_to(&self, seeks: u64, time: f64) {
        let mut kept = self.kept();
        let Some(before) = kept.decoded.filter(|_| sought(&kept) == seeks) else {
            return;
        };
        let time = match before {
            Decoded::To(place) => place.time.max(time),
            Decoded::Nothing | Decoded::Unknown => time,
        };
        let byte = kept.read_to;
        kept.decoded = Some(Decoded::To(Place { time, byte }));
        drop(kept);
        if before == Decoded::Nothing {
            self.tell();
        }
    }

    /// Records that the decoder passed the data of a seek.
    ///
    /// If the decoder had no output until then, [`Buffer::decoded`] returns
    /// [`Decoded::Unknown`], so that playback does not wait for it. `seeks` is
    /// the seek count that the decoder works for. If a newer seek exists, the
    /// call has no effect.
    pub fn skip_seek_output(&self, seeks: u64) {
        let mut kept = self.kept();
        if kept.decoded != Some(Decoded::Nothing) || sought(&kept) != seeks {
            return;
        }
        kept.decoded = Some(Decoded::Unknown);
        drop(kept);
        self.tell();
    }

    /// Records the duration of the file, in seconds, as the decoder found it.
    pub fn found_duration(&self, seconds: f64) {
        self.kept().duration = Some(seconds);
        self.tell();
    }

    /// Returns the duration of the file in seconds, or `None` until the
    /// decoder finds it.
    pub fn duration(&self) -> Option<f64> {
        self.kept().duration
    }

    /// Returns the segment that plays at `at`, or the first segment after it.
    ///
    /// `at` is in seconds. Returns `None` if there is no such segment yet.
    #[cfg(test)]
    pub fn segment_from(&self, at: f64) -> Option<Arc<Segment>> {
        let kept = self.kept();
        segment_from(&kept, at)
    }

    /// Waits for the segment that plays at `at`, or the first segment after
    /// it.
    ///
    /// `at` is in seconds, and `seeks` is the seek count that the caller works
    /// for. Returns `None` after a newer seek or a stop.
    pub fn wait_segment_from(&self, at: f64, seeks: u64) -> Option<Arc<Segment>> {
        let mut kept = self.kept();
        loop {
            if kept.stage == Stage::Stopped || sought(&kept) != seeks {
                return None;
            }
            if let Some(segment) = segment_from(&kept, at) {
                return Some(segment);
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Reads bytes of a file from position `at` into `into`, without waiting.
    ///
    /// Returns `None` if no bytes are there yet. The loader then fetches this
    /// position first.
    #[cfg(test)]
    pub fn read(&self, at: u64, into: &mut [u8]) -> Option<Read> {
        let mut kept = self.kept();
        let wanted = kept.wanted;
        let read = read_or_want(&mut kept, at, into);
        let changed = kept.wanted != wanted;
        drop(kept);
        if changed {
            self.tell();
        }
        read
    }

    /// Reads bytes of a file from position `at` into `into`, and waits until
    /// some are there.
    ///
    /// While the call waits, the loader fetches this position first. `seeks`
    /// is the seek count that the caller works for. Returns
    /// [`Read::Interrupted`] after a newer seek or a stop.
    pub fn wait_read(&self, at: u64, into: &mut [u8], seeks: u64) -> Read {
        let mut kept = self.kept();
        loop {
            if kept.stage == Stage::Stopped || sought(&kept) != seeks {
                return Read::Interrupted;
            }
            let wanted = kept.wanted;
            if let Some(read) = read_or_want(&mut kept, at, into) {
                return read;
            }
            if kept.wanted != wanted {
                drop(kept);
                self.tell();
                kept = self.kept();
                continue;
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Returns the byte position that the decoder waits for, or `None` if it
    /// does not wait. The loader must fetch this position first.
    pub fn wanted(&self) -> Option<u64> {
        self.kept().wanted
    }

    /// Seeks to `to`, in seconds, and wakes all waiting threads.
    pub fn seek(&self, to: f64) {
        self.change(|kept| {
            let seeks = sought(kept) + 1;
            kept.sought = Some(Sought { seeks, to });
            kept.wanted = None;
            kept.recent.clear();
            if kept.decoded.is_some() {
                kept.decoded = Some(Decoded::Nothing);
            }
        });
        self.tell();
    }

    /// Returns the last seek, or `None` before the first one.
    pub fn sought(&self) -> Option<Sought> {
        self.kept().sought
    }

    /// Stops the buffer for good, and wakes all waiting threads. No call waits
    /// after this.
    pub fn stop(&self) {
        self.change(|kept| kept.stage = Stage::Stopped);
        self.tell();
    }

    /// Waits for a seek that is newer than the seek count `seeks`.
    ///
    /// Returns `true` if there is one, or `false` if the buffer is stopped.
    pub fn wait_sought(&self, seeks: u64) -> bool {
        let mut kept = self.kept();
        loop {
            if kept.stage == Stage::Stopped {
                return false;
            }
            if sought(&kept) != seeks {
                return true;
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Waits until the kind of the media is known. Returns `None` if the
    /// buffer is stopped.
    pub fn wait_kind(&self) -> Option<Kind> {
        let mut kept = self.kept();
        loop {
            if kept.stage == Stage::Stopped {
                return None;
            }
            if kept.kind.is_some() {
                return kept.kind;
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Returns `true` if the buffer is stopped.
    pub fn stopped(&self) -> bool {
        self.kept().stage == Stage::Stopped
    }
}

fn sought(kept: &Kept) -> u64 {
    kept.sought.map_or(0, |sought| sought.seeks)
}

fn kept_len(kept: &Kept, at: u64) -> u64 {
    kept.bytes.get(&at).map_or(0, |run| run.len() as u64)
}

fn segment_from(kept: &Kept, at: f64) -> Option<Arc<Segment>> {
    let covering = kept
        .by_start
        .range(..=key(at + NEAR))
        .next_back()
        .map(|(_, segment)| segment)
        .filter(|segment| segment.end() > at + NEAR);
    covering
        .or_else(|| {
            kept.by_start
                .range(key(at)..)
                .next()
                .map(|(_, segment)| segment)
        })
        .cloned()
}

/// Read as `read` does, and want what isn't there.
fn read_or_want(kept: &mut Kept, at: u64, into: &mut [u8]) -> Option<Read> {
    let read = read(kept, at, into);
    match read {
        Some(Read::Bytes(count)) => {
            kept.read_to = at + count as u64;
            if kept.recent.len() >= RECENT {
                kept.recent.pop_front();
            }
            kept.recent.push_back(at);
        }
        Some(Read::End | Read::Interrupted) => {}
        None => kept.wanted = Some(at),
    }
    read
}

fn read(kept: &Kept, at: u64, into: &mut [u8]) -> Option<Read> {
    if let Some((&start, run)) = kept.bytes.range(..=at).next_back() {
        let end = start + run.len() as u64;
        if at < end {
            let from = usize::try_from(at - start).ok()?;
            let count = into.len().min(run.len() - from);
            copy(run, from, &mut into[..count]);
            return Some(Read::Bytes(count));
        }
    }
    let Some(Kind::File(file)) = kept.kind else {
        return None;
    };
    match file.whole {
        Some(whole) if at >= whole => Some(Read::End),
        None if kept.stage == Stage::Ended && kept.bytes.range(at..).next().is_none() => {
            Some(Read::End)
        }
        _ => None,
    }
}

/// Copy what `run` has from `from` into `into`, which it fills.
fn copy(run: &VecDeque<u8>, from: usize, into: &mut [u8]) {
    let (first, second) = run.as_slices();
    let (one, two) = into.split_at_mut(first.len().saturating_sub(from).min(into.len()));
    one.copy_from_slice(&first[from.min(first.len())..][..one.len()]);
    two.copy_from_slice(&second[from.saturating_sub(first.len())..][..two.len()]);
}

#[cfg(test)]
#[path = "tests/buffer.rs"]
mod tests;
