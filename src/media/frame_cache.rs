//! Frames decoded while a player is paused, kept to show again: a seek,
//! step or drag that lands on one shows it at once, without decoding.
//! Bounded in bytes, those for the earliest seek let go of first, of
//! those the furthest from where it went; filled around the playhead
//! while paused (`decoder::prefetch`), and emptied as it plays.
//!
//! A frame is found as an exact seek finds it: the first whose time and
//! its decoder's frame duration is past the time asked for, where the
//! frame decoded before it isn't (`Decoded::after`). A skip is found as
//! the demuxer lands it (`land`), from the keyframes known around it.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Bound;
#[cfg(test)]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering as Atomic};

use parking_lot::Mutex;

use super::decoder::{EXACT_SKIP, VideoFrame};
use super::picture::{Look, Picture};

/// How many bytes of frames a player keeps: some 80 frames of 1080p, 20
/// of 4K, 10 of 4K HDR.
pub const CACHE_BYTES: usize = 256 << 20;
/// The longest a frame shows, in seconds, as far back as one is looked
/// for from a time it may show at.
const LONGEST_FRAME: f64 = 1.0;

/// How a frame was made: of which pick of a video track, converted how.
/// A frame made otherwise than the player's frames are now isn't shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Made {
    /// The video track's pick, as `Shared::select_track` numbers them.
    pub pick: u64,
    pub look: Look,
}

/// A frame decoded, to keep.
pub struct Decoded {
    pub pts: f64,
    pub timestamp: Option<i64>,
    pub picture: Picture,
    /// How long a frame shows as its decoder has it: a seek to a time
    /// that far past it shows the next.
    pub duration: f64,
    /// When the frame decoded before it shows, decoded on to this one;
    /// none for the first decoded since a seek.
    pub after: Option<f64>,
}

/// Whom a frame is kept for: the playhead at `around` after the player's
/// seek numbered `seek`. Those for later seeks are wanted more, and of
/// those for one seek, those nearest its playhead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keeper {
    pub seek: u64,
    pub around: f64,
}

impl Keeper {
    /// How much a frame at `pts` is wanted: more, higher.
    fn stamp(self, pts: f64) -> u64 {
        // By the millisecond, within 49 days.
        let far = ((pts - self.around).abs() * 1000.0).min(f64::from(u32::MAX)) as u32;
        (self.seek & u64::from(u32::MAX)) << 32 | u64::from(u32::MAX - far)
    }
}

/// A frame kept, found.
#[derive(Clone)]
pub struct Found {
    pub pts: f64,
    pub timestamp: Option<i64>,
    pub picture: Picture,
}

impl Found {
    /// It, shown for the seek `serial`.
    pub fn shown(self, serial: u64) -> VideoFrame {
        VideoFrame {
            pts: self.pts,
            timestamp: self.timestamp,
            serial,
            picture: self.picture,
            lead: false,
        }
    }
}

/// Frames decoded, kept while its player is paused.
pub struct FrameCache {
    kept: Mutex<Kept>,
    /// How many frames it has taken in all, for tests to tell it's being
    /// filled.
    #[cfg(test)]
    taken: AtomicU64,
    /// Whether it's open, taking frames, to tell without waiting.
    takes: AtomicBool,
}

/// A time to order frames by.
#[derive(Clone, Copy, Debug)]
struct Time(f64);

impl PartialEq for Time {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Time {}

impl PartialOrd for Time {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Time {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

struct Kept {
    /// How the frames kept were made, while it takes frames: none while
    /// it plays.
    made: Option<Made>,
    bound: usize,
    used: usize,
    frames: BTreeMap<Time, Entry>,
    /// Keyframes a seek lands on, each with the next a seek lands on after
    /// it, where that's known: infinite past the last.
    keys: BTreeMap<Time, Option<f64>>,
}

struct Entry {
    timestamp: Option<i64>,
    picture: Picture,
    bytes: usize,
    /// From when an exact seek shows it, where it's known: when the frame
    /// decoded before it stops showing.
    from: Option<f64>,
    /// Till when it shows: its time and its decoder's frame duration.
    till: f64,
    /// How much it's wanted (`Keeper::stamp`).
    stamp: u64,
}

impl Entry {
    fn from(&self, pts: f64) -> f64 {
        self.from.unwrap_or(pts)
    }
}

impl FrameCache {
    /// Keeping no more than `bound` bytes of frames, and none till it's
    /// opened.
    pub fn new(bound: usize) -> Self {
        Self {
            kept: Mutex::new(Kept {
                made: None,
                bound,
                used: 0,
                frames: BTreeMap::new(),
                keys: BTreeMap::new(),
            }),
            #[cfg(test)]
            taken: AtomicU64::new(0),
            takes: AtomicBool::new(false),
        }
    }

    /// Whether it takes frames now: it's open.
    pub fn takes(&self) -> bool {
        self.takes.load(Atomic::Relaxed)
    }

    /// Take frames made as `made` from now on: those kept made otherwise
    /// let go of.
    pub fn open(&self, made: Made) {
        let mut kept = self.kept.lock();
        if kept.made != Some(made) {
            kept.clear();
            kept.made = Some(made);
        }
        self.takes.store(true, Atomic::Relaxed);
    }

    /// Let go of every frame, and take none till it's opened again.
    pub fn close(&self) {
        let mut kept = self.kept.lock();
        kept.clear();
        kept.made = None;
        self.takes.store(false, Atomic::Relaxed);
    }

    /// Keep `decoded`, made as `made`, for `keeper`, making room for it:
    /// whether it's kept. Not one made otherwise than it takes now, nor
    /// one it can't make room for without letting go of one kept or wanted
    /// more.
    pub fn keep(&self, made: Made, decoded: Decoded, keeper: Keeper) -> bool {
        let mut kept = self.kept.lock();
        if kept.made != Some(made) {
            return false;
        }
        let keeps = kept.keep(decoded, keeper);
        #[cfg(test)]
        if keeps {
            self.taken.fetch_add(1, Atomic::Relaxed);
        }
        keeps
    }

    /// Note that a seek lands on the keyframe at `key`, and the next it
    /// lands on after it is the one at `next`, where that's known: an
    /// infinite one, where there's none.
    pub fn keyframe(&self, made: Made, key: f64, next: Option<f64>) {
        let mut kept = self.kept.lock();
        if kept.made != Some(made) {
            return;
        }
        let known = kept.keys.entry(Time(key)).or_insert(None);
        if next.is_some() {
            *known = next;
        }
        if let Some(next) = next.filter(|next| next.is_finite()) {
            kept.keys.entry(Time(next)).or_insert(None);
        }
    }

    /// The frame an exact seek to `time` shows, if it's kept, made as
    /// `made`: wanted now as the playhead of the seek numbered `seek`.
    pub fn find(&self, made: Made, time: f64, seek: u64) -> Option<Found> {
        let mut kept = self.kept.lock();
        if kept.made != Some(made) {
            return None;
        }
        let at = kept.shown_at(time)?;
        Some(kept.use_frame(at, seek))
    }

    /// Where a skip to `time`, `forward` or back, lands and the frame it
    /// shows there, if the keyframes around it are known and that frame
    /// is kept, as `find` has it: on `time` within `EXACT_SKIP` of the
    /// keyframe before it, else on that keyframe going back, the one after
    /// it going forward, or on `time` where there's none after it.
    pub fn land(&self, made: Made, time: f64, forward: bool, seek: u64) -> Option<(f64, Found)> {
        let mut kept = self.kept.lock();
        if kept.made != Some(made) {
            return None;
        }
        let (&Time(key), &next) = kept.keys.range(..=Time(time)).next_back()?;
        let next = next.filter(|&next| next > time)?;
        let to = if time - key <= EXACT_SKIP {
            time
        } else if !forward {
            key
        } else if next.is_finite() {
            next
        } else {
            time
        };
        let at = kept.shown_at(to)?;
        Some((to, kept.use_frame(at, seek)))
    }

    /// Whether an exact seek to `time` shows a frame kept, made as `made`.
    pub fn has(&self, made: Made, time: f64) -> bool {
        let kept = self.kept.lock();
        kept.made == Some(made) && kept.shown_at(time).is_some()
    }

    /// The times from `from` to `to` an exact seek shows no frame kept at,
    /// made as `made`, in order: all of it if it takes none made so.
    pub fn gaps(&self, made: Made, from: f64, to: f64) -> Vec<(f64, f64)> {
        let kept = self.kept.lock();
        if from >= to {
            return Vec::new();
        }
        if kept.made != Some(made) {
            return vec![(from, to)];
        }
        let mut gaps = Vec::new();
        let mut covered = from;
        let start = Bound::Excluded(Time(from - LONGEST_FRAME));
        for (&Time(pts), entry) in kept.frames.range((start, Bound::Unbounded)) {
            let (shows, till) = (entry.from(pts), entry.till);
            if shows >= to {
                break;
            }
            if till <= covered {
                continue;
            }
            if shows > covered {
                gaps.push((covered, shows));
            }
            covered = till;
        }
        if covered < to {
            gaps.push((covered, to));
        }
        gaps
    }

    /// The keyframes known, as a seek lands on them, with the next after
    /// each where it's known.
    #[cfg(test)]
    pub fn keyframes(&self) -> Vec<(f64, Option<f64>)> {
        let kept = self.kept.lock();
        kept.keys
            .iter()
            .map(|(&Time(key), &next)| (key, next))
            .collect()
    }

    /// How many bytes of frames it keeps.
    #[cfg(test)]
    pub fn used(&self) -> usize {
        self.kept.lock().used
    }

    /// How many frames it keeps.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.lock().frames.len()
    }

    /// Whether it keeps no frame.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many frames it has taken in all.
    #[cfg(test)]
    pub fn taken(&self) -> u64 {
        self.taken.load(Atomic::Relaxed)
    }
}

/// A test waiting for a cache to go (`testing::until`) looks again as it
/// goes, the last hold on it let go of on a thread whose last change was
/// said before.
#[cfg(test)]
impl Drop for FrameCache {
    fn drop(&mut self) {
        crate::testing::changed();
    }
}

impl Kept {
    fn clear(&mut self) {
        self.frames.clear();
        self.keys.clear();
        self.used = 0;
    }

    fn keep(&mut self, decoded: Decoded, keeper: Keeper) -> bool {
        let stamp = keeper.stamp(decoded.pts);
        let key = Time(decoded.pts);
        let from = decoded.after.map(|after| after + decoded.duration);
        if let Some(entry) = self.frames.get_mut(&key) {
            // The same frame, decoded again.
            entry.stamp = entry.stamp.max(stamp);
            entry.from = from.or(entry.from);
            return true;
        }
        let bytes = decoded.picture.bytes();
        if bytes > self.bound {
            return false;
        }
        while self.used + bytes > self.bound {
            let least = self.frames.iter().min_by_key(|(_, entry)| entry.stamp);
            let Some((&key, entry)) = least.filter(|(_, entry)| entry.stamp < stamp) else {
                return false;
            };
            self.used -= entry.bytes;
            self.frames.remove(&key);
        }
        self.used += bytes;
        self.frames.insert(
            key,
            Entry {
                timestamp: decoded.timestamp,
                picture: decoded.picture,
                bytes,
                from,
                till: decoded.pts + decoded.duration,
                stamp,
            },
        );
        true
    }

    /// The time of the frame kept an exact seek to `time` shows: the first
    /// that shows till past it, if the one before it doesn't.
    fn shown_at(&self, time: f64) -> Option<Time> {
        let start = Bound::Excluded(Time(time - LONGEST_FRAME));
        let (&at, entry) =
            (self.frames.range((start, Bound::Unbounded))).find(|(_, entry)| entry.till > time)?;
        (entry.from(at.0) <= time).then_some(at)
    }

    /// The frame kept at `at`, now the playhead of the seek `seek`.
    fn use_frame(&mut self, at: Time, seek: u64) -> Found {
        let entry = self.frames.get_mut(&at).expect("found just now");
        let keeper = Keeper { seek, around: at.0 };
        entry.stamp = entry.stamp.max(keeper.stamp(at.0));
        Found {
            pts: at.0,
            timestamp: entry.timestamp,
            picture: entry.picture.clone(),
        }
    }
}

#[cfg(test)]
#[path = "tests/frame_cache.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/frame_cache_properties.rs"]
mod properties;
