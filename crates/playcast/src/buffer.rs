//! What a device keeps of what it fetched, for its decoder: an HLS
//! stream's segments by where they play, a file's bytes by where they are
//! in it, and the subtitles' cues. The loader puts in what comes, and lets
//! go of what's far behind where it plays. The decoder reads it on a thread
//! of its own, and waits for what isn't there yet; reading a file where
//! nothing is, it says where it reads, for the loader to fetch it first.
//! How far it decoded, and read to do so, the loader goes by.

use std::collections::{BTreeMap, VecDeque};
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

/// How many of the decoder's reads tell where it reads: some files keep
/// their sound far from their pictures, and it reads both by turns.
const RECENT: usize = 64;

/// How far a file is decoded: to `time`, with its bytes read to `byte`.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Place {
    pub time: f64,
    pub byte: u64,
}

/// How far what plays is decoded, since the last seek.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Decoded {
    /// It isn't known: nothing decodes it, or can.
    #[default]
    Unknown,
    /// It's yet to give what shows, or plays where nothing does.
    Nothing,
    /// To here.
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

    /// Tell `told` of each seek, stop, what the decoder wants, and once it
    /// gives something or nothing for a seek, from now on.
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
            kept.kind.get_or_insert(Kind::Segments);
            kept.by_start.insert(key(segment.start), Arc::new(segment));
        });
    }

    /// What it plays is a file.
    pub fn found_file(&self, file: File) {
        self.change(|kept| kept.kind = Some(Kind::File(file)));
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

    /// A stream that came to its end.
    pub fn stream_ended(&self) {
        self.change(|kept| {
            if kept.stage == Stage::Coming {
                kept.stage = Stage::Ended;
            }
        });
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
    /// bytes before `byte`, but for those from where its decoder reads.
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

    /// Where each run of a file's bytes kept starts and ends, in order, and
    /// how far it's decoded.
    pub fn runs(&self) -> (Vec<(u64, u64)>, Decoded) {
        let kept = self.kept();
        let runs = (kept.bytes.iter())
            .map(|(&at, run)| (at, at + run.len() as u64))
            .collect();
        (runs, kept.decoded.unwrap_or_default())
    }

    /// Whether a decoder decodes what plays, from now on.
    pub fn set_decodes(&self, decodes: bool) {
        {
            let mut kept = self.kept();
            kept.decoded = decodes.then_some(Decoded::Nothing);
        }
        self.tell();
    }

    /// How far what plays is decoded, since the last seek.
    pub fn decoded(&self) -> Decoded {
        self.kept().decoded.unwrap_or_default()
    }

    /// Its decoder gave what plays to `time`, for the seek `seeks`.
    pub fn gave(&self, seeks: u64, time: f64) {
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

    /// Its decoder went on past what it had for the seek `seeks`: where it
    /// gave nothing of it, there's nothing to wait for.
    pub fn went_on(&self, seeks: u64) {
        let mut kept = self.kept();
        if kept.decoded != Some(Decoded::Nothing) || sought(&kept) != seeks {
            return;
        }
        kept.decoded = Some(Decoded::Unknown);
        drop(kept);
        self.tell();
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
            if kept.stage == Stage::Stopped || sought(&kept) != seeks {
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
            kept.recent.clear();
            if kept.decoded.is_some() {
                kept.decoded = Some(Decoded::Nothing);
            }
        });
        self.tell();
    }

    pub fn sought(&self) -> Option<Sought> {
        self.kept().sought
    }

    /// Stop: whoever waits lets go, and nothing more is waited for.
    pub fn stop(&self) {
        self.change(|kept| kept.stage = Stage::Stopped);
        self.tell();
    }

    /// Wait for a seek after `seeks`: whether one came, before a stop.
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

    /// Wait till what it keeps is known, or it's stopped.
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
