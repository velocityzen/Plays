//! What a device keeps of what it fetched, for its decoder: an HLS
//! stream's segments by where they play, a file's bytes by where they are
//! in it, and the subtitles' cues. The loader puts in what comes, and lets
//! go of what's far behind where it plays. The decoder reads it on a thread
//! of its own, and waits for what isn't there yet; reading a file where
//! nothing is, it says where it reads, for the loader to fetch it first.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// A segment fetched, with its version's init segment, if it has one.
#[derive(Debug)]
pub struct Segment {
    pub name: String,
    pub version: usize,
    /// Where it plays, and how long, in seconds.
    pub start: f64,
    pub duration: f64,
    pub init: Option<Arc<Vec<u8>>>,
    pub bytes: Vec<u8>,
    /// The last of a stream that ended: what's decoded of it comes out at
    /// its end, none following.
    pub last: bool,
}

impl Segment {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    /// Its bytes to read: the init segment's, then its own.
    pub fn whole(&self) -> Vec<u8> {
        let mut whole = self
            .init
            .as_ref()
            .map_or_else(Vec::new, |init| init.to_vec());
        whole.extend_from_slice(&self.bytes);
        whole
    }
}

/// What a file is, once its first fetch says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct File {
    /// How long it is, in bytes, if said.
    pub whole: Option<u64>,
    /// Whether it's fetched in ranges, or read as a stream as it comes.
    pub ranged: bool,
}

/// What's kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Segments,
    File(File),
}

/// What a read of a file gives.
#[derive(PartialEq, Eq, Debug)]
pub enum Read {
    /// This many bytes.
    Bytes(usize),
    /// Its end.
    End,
    /// Nothing: what plays was sought or stopped meanwhile.
    Interrupted,
}

/// What it was last told to seek to, the seeks counted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sought {
    pub seeks: u64,
    pub to: f64,
}

#[derive(Default)]
struct Kept {
    kind: Option<File>,
    segments: bool,
    /// By where they start, in microseconds.
    by_start: BTreeMap<i64, Arc<Segment>>,
    /// A file's bytes, by where each run of them starts; none touching.
    bytes: BTreeMap<u64, Vec<u8>>,
    /// Whether a stream came to its end.
    ended: bool,
    /// How long a file lasts, as its decoder found.
    duration: Option<f64>,
    /// Where the decoder waits to read a file.
    wanted: Option<u64>,
    /// The cues' WebVTT, by their index in the subtitles' playlist.
    cues: BTreeMap<usize, Arc<str>>,
    sought: Option<Sought>,
    stopped: bool,
}

/// Told of a seek, a stop, or what the decoder wants.
type Told = Box<dyn Fn() + Send + Sync>;

/// What a device keeps, shared by its loader and its decoder.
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

    /// Tell `told` of each seek, stop, and what the decoder wants, from
    /// now on.
    pub fn when_told(&self, told: Told) {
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

    /// A segment that came.
    pub fn put_segment(&self, segment: Segment) {
        self.change(|kept| {
            kept.segments = true;
            kept.by_start.insert(key(segment.start), Arc::new(segment));
        });
    }

    /// What it plays is a file.
    pub fn found_file(&self, file: File) {
        self.change(|kept| kept.kind = Some(file));
    }

    /// Bytes of a file that came, from `from`.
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
            run[over..over + both].copy_from_slice(&piece[..both]);
            run.extend_from_slice(&piece[both..]);
            // Runs it overlaps or touches after.
            let end = start + run.len() as u64;
            let after: Vec<u64> = kept
                .bytes
                .range(start + 1..=end)
                .map(|(&at, _)| at)
                .collect();
            for at in after {
                let next = kept.bytes.remove(&at).unwrap_or_default();
                let past = at + next.len() as u64;
                if past > end {
                    let skip = usize::try_from(end - at).unwrap_or(usize::MAX);
                    run.extend_from_slice(&next[skip..]);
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

    /// A stream that came to its end.
    pub fn stream_ended(&self) {
        self.change(|kept| kept.ended = true);
    }

    /// The WebVTT of cue `index`, as it came.
    pub fn put_cues(&self, index: usize, text: &str) {
        self.change(|kept| {
            kept.cues.insert(index, text.into());
        });
    }

    /// The cues' WebVTT that came, in their playlist's order.
    pub fn cues(&self) -> Vec<Arc<str>> {
        self.kept().cues.values().cloned().collect()
    }

    /// Let go of the segments that end before `time`, and of a file's
    /// bytes before `byte`.
    pub fn forget_before(&self, time: f64, byte: u64) {
        let mut kept = self.kept();
        kept.by_start.retain(|_, segment| segment.end() > time);
        let runs: Vec<u64> = kept.bytes.range(..byte).map(|(&at, _)| at).collect();
        for at in runs {
            let Some(run) = kept.bytes.remove(&at) else {
                continue;
            };
            let end = at + run.len() as u64;
            if end > byte {
                let skip = usize::try_from(byte - at).unwrap_or(usize::MAX);
                kept.bytes.insert(byte, run[skip..].to_vec());
            }
        }
    }

    /// How long the file kept lasts, in seconds, as its decoder found.
    pub fn found_duration(&self, seconds: f64) {
        self.kept().duration = Some(seconds);
        self.tell();
    }

    pub fn duration(&self) -> Option<f64> {
        self.kept().duration
    }

    /// The segment that plays at `at`, or the first after it.
    #[cfg(test)]
    pub fn segment_from(&self, at: f64) -> Option<Arc<Segment>> {
        let kept = self.kept();
        segment_from(&kept, at)
    }

    /// The segment that plays at `at`, or the first after it, once there:
    /// `None` if what plays is sought or stopped first.
    pub fn wait_segment_from(&self, at: f64, seeks: u64) -> Option<Arc<Segment>> {
        let mut kept = self.kept();
        loop {
            if kept.stopped || sought(&kept) != seeks {
                return None;
            }
            if let Some(segment) = segment_from(&kept, at) {
                return Some(segment);
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Read a file's bytes from `at` into `into`, as far as they came,
    /// without waiting: `None` if none are there yet, which wants them.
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

    /// Read a file's bytes from `at` into `into`, waiting for them to come
    /// while `seeks` is the seeks counted. Waiting, it wants them.
    pub fn wait_read(&self, at: u64, into: &mut [u8], seeks: u64) -> Read {
        let mut kept = self.kept();
        loop {
            if kept.stopped || sought(&kept) != seeks {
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

    /// Where the decoder waits to read a file: fetched first.
    pub fn wanted(&self) -> Option<u64> {
        self.kept().wanted
    }

    /// Seek to `to`: whoever waits lets go.
    pub fn seek(&self, to: f64) {
        self.change(|kept| {
            let seeks = sought(kept) + 1;
            kept.sought = Some(Sought { seeks, to });
            kept.wanted = None;
        });
        self.tell();
    }

    pub fn sought(&self) -> Option<Sought> {
        self.kept().sought
    }

    /// Stop: whoever waits lets go, and nothing more is waited for.
    pub fn stop(&self) {
        self.change(|kept| kept.stopped = true);
        self.tell();
    }

    /// Wait for a seek after `seeks`: whether one came, before a stop.
    pub fn wait_sought(&self, seeks: u64) -> bool {
        let mut kept = self.kept();
        loop {
            if kept.stopped {
                return false;
            }
            if sought(&kept) != seeks {
                return true;
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Wait till what it keeps is known, or it's stopped.
    pub fn wait_kind(&self) -> Option<Kind> {
        let mut kept = self.kept();
        loop {
            if kept.stopped {
                return None;
            }
            match (kept.kind, kept.segments) {
                (Some(file), _) => return Some(Kind::File(file)),
                (None, true) => return Some(Kind::Segments),
                (None, false) => {}
            }
            kept = self.came.wait(kept).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn stopped(&self) -> bool {
        self.kept().stopped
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
    if read.is_none() {
        kept.wanted = Some(at);
    }
    read
}

fn read(kept: &Kept, at: u64, into: &mut [u8]) -> Option<Read> {
    if let Some((&start, run)) = kept.bytes.range(..=at).next_back() {
        let end = start + run.len() as u64;
        if at < end {
            let from = usize::try_from(at - start).ok()?;
            let count = into.len().min(run.len() - from);
            into[..count].copy_from_slice(&run[from..from + count]);
            return Some(Read::Bytes(count));
        }
    }
    let file = kept.kind?;
    match file.whole {
        Some(whole) if at >= whole => Some(Read::End),
        None if kept.ended && kept.bytes.range(at..).next().is_none() => Some(Read::End),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/buffer.rs"]
mod tests;
