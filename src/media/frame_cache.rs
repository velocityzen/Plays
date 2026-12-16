//! Frames decoded while a player is paused, kept to show again: a seek,
//! step or drag that lands on one shows it at once, without decoding.
//! Bounded in bytes, those for the earliest seek let go of first, of
//! those the furthest from where it went; filled around the playhead
//! while paused (`decoder::prefetch`), and emptied as it plays.
//!
//! One cache for every player of a file (`join`), each a taker of its
//! own. Each taker's frames are ranked by how many of its own seeks ago
//! they were kept for, then by how far they are from its playhead then,
//! so that no taker's later seeks push out another's frames. Frames made
//! otherwise (another track, another look) are kept apart, for the takers
//! that make them so. Its bound grows with the players joined.
//!
//! Beside another player of the file, a player playing keeps its frames
//! too, for one playing behind it to show rather than decode (`follow`).
//! Those ahead of a playhead playing, within half each player's share of
//! the bound (`reach`), are wanted as a paused one's, the nearer the
//! more. Those behind every one, or past its reach, go at once. A player
//! follows only one playing in front of it, and decodes its own again as
//! soon as none plays in front.
//!
//! A frame is found as an exact seek finds it: the first whose time and
//! its decoder's frame duration is past the time asked for, where the
//! frame decoded before it isn't (`Decoded::after`). A skip is found as
//! the demuxer lands it (`land`), from the keyframes known around it.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::ops::Bound;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as Atomic};
use std::sync::{Arc, Weak};

use super::decoder::{EXACT_SKIP, VideoFrame};
use super::picture::{Look, Picture};
use super::source::Source;

/// How many bytes of frames a player keeps: some 170 frames of 1080p, 40
/// of 4K, 20 of 4K HDR.
pub const CACHE_BYTES: usize = 512 << 20;
/// How many bytes of frames all caches keep together in a test: as much as
/// its caches would keep alone, whatever the machine it runs on has.
#[cfg(test)]
const TEST_BUDGET: usize = 64 * CACHE_BYTES;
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

/// Whom a frame is kept for: the playhead at `around` after the seek
/// numbered `seek` of the player taking frames as `taker`, `playing` or
/// paused. Of a taker's, those for later seeks are wanted more, and of
/// those for one seek, those nearest its playhead. One kept while playing
/// is wanted as it's ahead of a playhead playing, and less once none is
/// before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keeper {
    pub taker: u64,
    pub seek: u64,
    pub around: f64,
    pub playing: bool,
}

impl Keeper {
    /// Who wants a frame at `pts`, and how much. Kept playing, a frame
    /// behind every playhead goes, the earliest first.
    fn stamp(self, pts: f64) -> Stamp {
        let close = if self.playing {
            (pts.max(0.0) * 1000.0).min(f64::from(u32::MAX)) as u32
        } else {
            closeness(pts - self.around)
        };
        Stamp {
            taker: self.taker,
            seek: self.seek,
            close,
            playing: self.playing,
        }
    }
}

/// How close a frame `far` seconds from a playhead is: by the millisecond,
/// within 49 days.
fn closeness(far: f64) -> u32 {
    u32::MAX - (far.abs() * 1000.0).min(f64::from(u32::MAX)) as u32
}

/// Who wants a frame, and how much: for the seek `seek` of the taker
/// `taker`, `close` to its playhead then, paused, or later, `playing`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    taker: u64,
    seek: u64,
    close: u32,
    playing: bool,
}

/// How much a frame is wanted now: by how many of its taker's seeks ago
/// it was wanted, none for the latest, then how close.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    tier: i64,
    close: u32,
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

/// A taker playing, after the frame it queued last: at `after`, made as
/// `made`, for its seek `seek`, its playhead at `now`, at `rate` media
/// seconds a second, `following` another already or not.
#[derive(Clone, Copy, Debug)]
pub struct Follow {
    pub taker: u64,
    pub made: Made,
    pub seek: u64,
    pub now: f64,
    pub rate: f64,
    pub after: f64,
    pub following: bool,
}

/// What a taker following another finds after the frame it queued last.
pub enum Followed {
    /// The next frame, kept.
    Frame(Found),
    /// Not yet: another taker playing as it does, level with it, decodes
    /// it.
    Coming,
    /// Neither: it decodes its own.
    Not,
}

/// What wakes a taker that follows another.
pub trait Bell: Send + Sync {
    fn ring(&self);
}

/// Ring each of `bells`.
fn ring(bells: Vec<Arc<dyn Bell>>) {
    for bell in bells {
        bell.ring();
    }
}

/// Frames decoded, kept while its players are paused, and while they play
/// beside others of the file.
pub struct FrameCache {
    kept: parking_lot::Mutex<Kept>,
    /// How many players it's the cache of.
    players: AtomicUsize,
    /// How many frames it has taken in all, for tests to tell it's being
    /// filled.
    #[cfg(test)]
    taken: AtomicU64,
    /// Whether it's open, taking frames, to tell without waiting.
    takes: AtomicBool,
    /// When its players were drawn last, by the count of draws (`DRAWS`).
    drawn: AtomicU64,
    /// Whether it keeps less than it wants, its files over their budget.
    short: AtomicBool,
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

/// A taker: how its frames are made, its latest seek seen, how it plays,
/// if it does, and whether it follows another, leading none then.
#[derive(Clone, Copy, Debug)]
struct Taker {
    made: Made,
    seek: u64,
    playing: Option<Playing>,
    following: bool,
}

/// A taker playing: at `rate` media seconds a second, its playhead last
/// seen at `at`, and the latest frame it kept at `ahead`, decoded ahead of
/// it.
#[derive(Clone, Copy, Debug)]
struct Playing {
    rate: f64,
    at: f64,
    ahead: f64,
}

struct Kept {
    takers: HashMap<u64, Taker>,
    /// How each kind of frame kept is made, by its slot; none for a slot
    /// free.
    mades: Vec<Option<Made>>,
    bound: usize,
    used: usize,
    frames: BTreeMap<(usize, Time), Entry>,
    /// The frames kept while playing, as their stamps say: those let go
    /// of once no playhead reaches them.
    playing: BTreeSet<(usize, Time)>,
    /// The pictures of frames let go of, dropped once the lock's let go
    /// of: one on the GPU takes a while to go.
    gone: Vec<Picture>,
    /// Keyframes a seek lands on, of each pick of a video track, each with
    /// the next a seek lands on after it, where that's known: infinite past
    /// the last.
    keys: HashMap<u64, BTreeMap<Time, Option<f64>>>,
    /// What wakes each taker that follows another.
    bells: HashMap<u64, Weak<dyn Bell>>,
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
    /// Who wants it, and how much.
    stamp: Stamp,
}

impl Entry {
    fn from(&self, pts: f64) -> f64 {
        self.from.unwrap_or(pts)
    }
}

/// The cache's lock, held: the pictures let go of under it are dropped
/// once it's let go of.
struct Locked<'a>(Option<parking_lot::MutexGuard<'a, Kept>>);

impl std::ops::Deref for Locked<'_> {
    type Target = Kept;

    fn deref(&self) -> &Kept {
        self.0.as_ref().expect("held till dropped")
    }
}

impl std::ops::DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut Kept {
        self.0.as_mut().expect("held till dropped")
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        let gone = self.0.as_mut().map(|kept| std::mem::take(&mut kept.gone));
        drop(self.0.take());
        drop(gone);
    }
}

#[cfg(test)]
thread_local! {
    /// How many times this thread took a cache's lock, for tests.
    static LOCKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread took a cache's lock so far, for tests.
#[cfg(test)]
pub fn locks_here() -> usize {
    LOCKS.with(std::cell::Cell::get)
}

impl FrameCache {
    /// Hold its lock.
    fn lock(&self) -> Locked<'_> {
        #[cfg(test)]
        LOCKS.with(|locks| locks.set(locks.get() + 1));
        Locked(Some(self.kept.lock()))
    }

    /// Keeping no more than `bound` bytes of frames, and none till it's
    /// opened.
    pub fn new(bound: usize) -> Self {
        Self {
            kept: parking_lot::Mutex::new(Kept {
                takers: HashMap::new(),
                mades: Vec::new(),
                bound,
                used: 0,
                frames: BTreeMap::new(),
                playing: BTreeSet::new(),
                gone: Vec::new(),
                keys: HashMap::new(),
                bells: HashMap::new(),
            }),
            players: AtomicUsize::new(1),
            #[cfg(test)]
            taken: AtomicU64::new(0),
            takes: AtomicBool::new(false),
            drawn: AtomicU64::new(0),
            short: AtomicBool::new(false),
        }
    }

    /// Whether it's the cache of more players than one, of one file.
    pub fn shared(&self) -> bool {
        self.players.load(Atomic::Relaxed) > 1
    }

    /// Whether it takes frames now: it's open for some taker.
    pub fn takes(&self) -> bool {
        self.takes.load(Atomic::Relaxed)
    }

    /// Note that a player of it was drawn now: over their budget, the
    /// caches of players drawn latest keep most.
    pub fn drawn_now(&self) {
        let draw = DRAWS.fetch_add(1, Atomic::Relaxed) + 1;
        self.drawn.store(draw, Atomic::Relaxed);
    }

    /// Whether it keeps less than it wants, its files over their budget.
    pub fn is_short(&self) -> bool {
        self.short.load(Atomic::Relaxed)
    }

    /// What it wants of its files' budget, growing with its players as
    /// `growth` says.
    fn want(&self, growth: Growth) -> Want {
        let kept = self.lock();
        Want {
            bytes: growth.bound(self.players.load(Atomic::Relaxed)),
            takes: !kept.takers.is_empty(),
            playing: kept.takers.values().any(|t| t.playing.is_some()),
            drawn: self.drawn.load(Atomic::Relaxed),
        }
    }

    /// Take frames made as `made` from now on, for the one taker of a
    /// cache of its own.
    #[cfg(test)]
    pub fn open(&self, made: Made) {
        self.open_for(0, made);
    }

    /// Let go of every frame, whichever taker's, and take none till a
    /// taker opens it again.
    #[cfg(test)]
    pub fn close(&self) {
        let mut kept = self.lock();
        kept.takers.clear();
        kept.clear();
        self.takes.store(false, Atomic::Relaxed);
    }

    /// Take frames made as `made` for `taker` from now on: those it kept
    /// made otherwise let go of, where no other taker makes them so.
    pub fn open_for(&self, taker: u64, made: Made) {
        let mut kept = self.lock();
        let before = kept.takers.get(&taker).copied();
        let taker_now = Taker {
            made,
            seek: before.map_or(0, |t| t.seek),
            playing: before.and_then(|t| t.playing),
            following: before.is_some_and(|t| t.following),
        };
        kept.takers.insert(taker, taker_now);
        kept.slot_for(made);
        if let Some(before) = before
            && before.made != made
        {
            kept.let_go_unused(before.made);
        }
        self.takes.store(true, Atomic::Relaxed);
    }

    /// Take no more frames for `taker`: those no other taker makes so let
    /// go of.
    pub fn close_for(&self, taker: u64) {
        let mut kept = self.lock();
        kept.bells.remove(&taker);
        if let Some(before) = kept.takers.remove(&taker) {
            kept.let_go_unused(before.made);
        }
        if kept.takers.is_empty() {
            kept.clear();
        }
        self.takes.store(!kept.takers.is_empty(), Atomic::Relaxed);
        let bells = kept.bells_but(taker);
        drop(kept);
        ring(bells);
    }

    /// Note that `taker` plays at `rate` media seconds a second from its
    /// playhead at `at` on, or that it doesn't, paused, or plays on from
    /// a seek: what it kept before isn't ahead of it.
    pub fn play_for(&self, taker: u64, rate: Option<f64>, at: f64) {
        let mut kept = self.lock();
        if let Some(t) = kept.takers.get_mut(&taker) {
            t.playing = rate.map(|rate| Playing {
                rate,
                at,
                ahead: at,
            });
        }
        let bells = kept.bells_but(taker);
        drop(kept);
        ring(bells);
    }

    /// Let go of every frame kept, whichever taker's: its takers take on,
    /// and the keyframes known stay. Those following another are rung, to
    /// find the frames they follow on to gone and decode their own.
    #[cfg(any(test, debug_assertions))]
    pub fn clear(&self) {
        let mut kept = self.lock();
        kept.let_go_of_all();
        let bells = kept.bells_where(|_| true);
        drop(kept);
        ring(bells);
    }

    /// Keep no more than `bound` bytes from now on, letting go of those
    /// wanted least past it.
    pub fn set_bound(&self, bound: usize) {
        let mut kept = self.lock();
        kept.bound = bound;
        if kept.used > kept.bound {
            let playheads = kept.playheads();
            let mut least = kept.least_first(&playheads);
            while kept.used > kept.bound
                && let Some(Reverse((_, key))) = least.pop()
            {
                kept.remove(key);
            }
        }
    }

    /// Keep `decoded`, made as `made`, for `keeper`, making room for it:
    /// whether it's kept. Not one made otherwise than a taker takes now,
    /// nor one it can't make room for without letting go of one kept or
    /// wanted more.
    pub fn keep(&self, made: Made, decoded: Decoded, keeper: Keeper) -> bool {
        let mut kept = self.lock();
        let Some(slot) = kept.slot_of(made) else {
            return false;
        };
        kept.saw(keeper.taker, keeper.seek);
        if keeper.playing {
            kept.played(keeper.taker, keeper.around, Some(decoded.pts));
        }
        let keeps = kept.keep(slot, decoded, keeper);
        #[cfg(test)]
        if keeps {
            self.taken.fetch_add(1, Atomic::Relaxed);
        }
        // Those following it find it, or that it's gone.
        let bells = if keeper.playing {
            kept.bells_but(keeper.taker)
        } else {
            Vec::new()
        };
        drop(kept);
        ring(bells);
        keeps
    }

    /// Note that a seek lands on the keyframe at `key`, and the next it
    /// lands on after it is the one at `next`, where that's known: an
    /// infinite one, where there's none.
    pub fn keyframe(&self, made: Made, key: f64, next: Option<f64>) {
        let mut kept = self.lock();
        if kept.slot_of(made).is_none() {
            return;
        }
        let keys = kept.keys.entry(made.pick).or_default();
        let known = keys.entry(Time(key)).or_insert(None);
        if next.is_some() {
            *known = next;
        }
        if let Some(next) = next.filter(|next| next.is_finite()) {
            keys.entry(Time(next)).or_insert(None);
        }
    }

    /// The frame an exact seek to `time` shows, if it's kept, made as
    /// `made`: wanted now as the playhead of the seek numbered `seek`, of
    /// the one taker.
    #[cfg(test)]
    pub fn find(&self, made: Made, time: f64, seek: u64) -> Option<Found> {
        self.find_for(0, made, time, seek)
    }

    /// As `find`, for `taker`.
    pub fn find_for(&self, taker: u64, made: Made, time: f64, seek: u64) -> Option<Found> {
        let mut kept = self.lock();
        let slot = kept.slot_of(made)?;
        kept.saw(taker, seek);
        let at = kept.shown_at(slot, time)?;
        Some(kept.use_frame(slot, at, keeper_at(taker, seek, at.0)))
    }

    /// What `follower` finds after the frame it queued last: as `Follow`
    /// says, whose frame shows from `till` on.
    pub fn follow(&self, follower: Follow, till: f64) -> Followed {
        let mut kept = self.lock();
        let Follow {
            taker,
            made,
            seek,
            now,
            rate,
            after,
            following,
        } = follower;
        let open = kept.takers.get(&taker).is_some_and(|t| t.made == made);
        let Some(slot) = kept.slot_of(made).filter(|_| open) else {
            return Followed::Not;
        };
        kept.saw(taker, seek);
        kept.played(taker, now, None);
        let frame = till - after;
        let (fronted, ahead) = kept.front(taker, made, rate, now, 2.0 * frame);
        let found = kept.shown_at(slot, till);
        let takes = if following {
            // On while another plays in front of it: once none does, it
            // decodes its own at once, the fewer frames after the keyframe
            // to decode again, and those behind follow it.
            fronted && found.is_some()
        } else {
            // Starting, only on frames one in front decodes, kept through to
            // its latest within half the reach, so as not to stop soon after.
            found.zip(ahead).is_some_and(|(at, ahead)| {
                ahead >= at.0 && kept.kept_through(slot, till, ahead, kept.reach() / 2)
            })
        };
        if let Some(at) = found.filter(|_| takes) {
            let keeper = Keeper {
                taker,
                seek,
                around: now,
                playing: true,
            };
            if let Some(t) = kept.takers.get_mut(&taker) {
                t.following = true;
            }
            return Followed::Frame(kept.use_frame(slot, at, keeper));
        }
        // Following one in front level with it, that one decodes the next
        // yet, as it plays.
        match ahead {
            Some(ahead) if following && (ahead - after).abs() < frame / 2.0 => Followed::Coming,
            _ => Followed::Not,
        }
    }

    /// Whether `taker` takes frames now, and at what speed it plays, if
    /// it does: for tests.
    #[cfg(test)]
    pub fn taker(&self, taker: u64) -> Option<Option<f64>> {
        let kept = self.lock();
        (kept.takers.get(&taker)).map(|t| t.playing.map(|playing| playing.rate))
    }

    /// Ring `taker`'s `bell` as another taker playing keeps a frame, plays
    /// or not, or goes: while it follows, or no more, `None`.
    pub fn follow_for(&self, taker: u64, bell: Option<Weak<dyn Bell>>) {
        let mut kept = self.lock();
        if let Some(t) = kept.takers.get_mut(&taker) {
            t.following = bell.is_some();
        }
        match bell {
            Some(bell) => kept.bells.insert(taker, bell),
            None => kept.bells.remove(&taker),
        };
    }

    /// Where a skip to `time`, `forward` or back, lands and the frame it
    /// shows there, if the keyframes around it are known and that frame
    /// is kept, as `find` has it: on `time` within `EXACT_SKIP` of the
    /// keyframe before it, else on that keyframe going back, the one after
    /// it going forward, or on `time` where there's none after it.
    #[cfg(test)]
    pub fn land(&self, made: Made, time: f64, forward: bool, seek: u64) -> Option<(f64, Found)> {
        self.land_for(0, made, time, forward, seek)
    }

    /// As `land`, for `taker`.
    pub fn land_for(
        &self,
        taker: u64,
        made: Made,
        time: f64,
        forward: bool,
        seek: u64,
    ) -> Option<(f64, Found)> {
        let mut kept = self.lock();
        let slot = kept.slot_of(made)?;
        kept.saw(taker, seek);
        let keys = kept.keys.get(&made.pick)?;
        let (&Time(key), &next) = keys.range(..=Time(time)).next_back()?;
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
        let at = kept.shown_at(slot, to)?;
        Some((to, kept.use_frame(slot, at, keeper_at(taker, seek, at.0))))
    }

    /// Whether an exact seek to `time` shows a frame kept, made as `made`.
    pub fn has(&self, made: Made, time: f64) -> bool {
        let kept = self.lock();
        kept.slot_of(made)
            .is_some_and(|slot| kept.shown_at(slot, time).is_some())
    }

    /// The picture an exact seek to `time` shows, of a frame kept of the
    /// pick `pick` made any way a taker takes, with the time it shows
    /// from, and till when it shows: for a preview, which makes its own
    /// look.
    pub fn peek(&self, pick: u64, time: f64) -> Option<(Found, f64)> {
        let kept = self.lock();
        (0..kept.mades.len())
            .filter(|&slot| kept.mades[slot].is_some_and(|made| made.pick == pick))
            .find_map(|slot| {
                let at = kept.shown_at(slot, time)?;
                let entry = kept.frames.get(&(slot, at))?;
                let found = Found {
                    pts: at.0,
                    timestamp: entry.timestamp,
                    picture: entry.picture.clone(),
                };
                Some((found, entry.till))
            })
    }

    /// The times from `from` to `to` an exact seek shows no frame kept at,
    /// made as `made`, in order: all of it if it takes none made so.
    pub fn gaps(&self, made: Made, from: f64, to: f64) -> Vec<(f64, f64)> {
        let kept = self.lock();
        if from >= to {
            return Vec::new();
        }
        let Some(slot) = kept.slot_of(made) else {
            return vec![(from, to)];
        };
        let mut gaps = Vec::new();
        let mut covered = from;
        let start = Bound::Excluded((slot, Time(from - LONGEST_FRAME)));
        let end = Bound::Included((slot, Time(f64::INFINITY)));
        for (&(_, Time(pts)), entry) in kept.frames.range((start, end)) {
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

    /// How many bytes of frames it keeps, and may.
    #[cfg(any(test, debug_assertions))]
    pub fn usage(&self) -> (usize, usize) {
        let kept = self.lock();
        (kept.used, kept.bound)
    }

    /// The keyframes known, as a seek lands on them, with the next after
    /// each where it's known, of every pick.
    #[cfg(test)]
    pub fn keyframes(&self) -> Vec<(f64, Option<f64>)> {
        let kept = self.lock();
        let mut keys: Vec<_> = (kept.keys.values())
            .flat_map(|keys| keys.iter().map(|(&Time(key), &next)| (key, next)))
            .collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        keys
    }

    /// How many bytes of frames it keeps.
    #[cfg(test)]
    pub fn used(&self) -> usize {
        self.lock().used
    }

    /// How many frames it keeps.
    #[cfg(any(test, debug_assertions))]
    pub fn len(&self) -> usize {
        self.lock().frames.len()
    }

    /// How many players it's the cache of, one at least.
    #[cfg(any(test, debug_assertions))]
    pub fn players(&self) -> usize {
        self.players.load(Atomic::Relaxed)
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
        self.let_go_of_all();
        self.keys.clear();
        self.mades.clear();
    }

    /// Let go of every frame kept.
    fn let_go_of_all(&mut self) {
        let frames = std::mem::take(&mut self.frames);
        self.gone
            .extend(frames.into_values().map(|entry| entry.picture));
        self.playing.clear();
        self.used = 0;
    }

    /// The slot of frames made as `made`, where a taker takes them.
    fn slot_of(&self, made: Made) -> Option<usize> {
        self.mades.iter().position(|m| *m == Some(made))
    }

    fn slot_for(&mut self, made: Made) -> usize {
        if let Some(slot) = self.slot_of(made) {
            return slot;
        }
        match self.mades.iter().position(Option::is_none) {
            Some(free) => {
                self.mades[free] = Some(made);
                free
            }
            None => {
                self.mades.push(Some(made));
                self.mades.len() - 1
            }
        }
    }

    /// Let go of the frames made as `made`, if no taker makes them so.
    fn let_go_unused(&mut self, made: Made) {
        if self.takers.values().any(|t| t.made == made) {
            return;
        }
        let Some(slot) = self.slot_of(made) else {
            return;
        };
        let gone: Vec<_> = (self
            .frames
            .range((slot, Time(f64::NEG_INFINITY))..=(slot, Time(f64::INFINITY))))
        .map(|(&key, _)| key)
        .collect();
        for key in gone {
            self.remove(key);
        }
        self.mades[slot] = None;
        if !self.takers.values().any(|t| t.made.pick == made.pick) {
            self.keys.remove(&made.pick);
        }
    }

    /// Note `taker`'s seek `seek`, the latest if it's later than those
    /// before.
    fn saw(&mut self, taker: u64, seek: u64) {
        if let Some(t) = self.takers.get_mut(&taker) {
            t.seek = t.seek.max(seek);
        }
    }

    /// Note that `taker`, if it plays, has its playhead at `at`, and kept
    /// the frame at `kept`, if it did.
    fn played(&mut self, taker: u64, at: f64, kept: Option<f64>) {
        let Some(t) = self.takers.get_mut(&taker) else {
            return;
        };
        let made = t.made;
        let Some(playing) = t.playing.as_mut() else {
            return;
        };
        playing.at = at;
        if let Some(pts) = kept {
            playing.ahead = playing.ahead.max(pts);
        }
        if let Some(slot) = self.slot_of(made) {
            self.let_go_unreached(slot);
        }
    }

    /// How many bytes of frames ahead of a playhead playing are kept for
    /// it to follow on to: half its share of the bound.
    fn reach(&self) -> usize {
        self.bound / 2 / self.takers.len().max(1)
    }

    /// Let go of the frames in `slot` kept while playing that no playhead
    /// playing there reaches: shown before each, or further ahead of the
    /// nearest behind than `reach` bytes of such frames.
    fn let_go_unreached(&mut self, slot: usize) {
        let heads = self.heads_in(slot);
        if heads.is_empty() {
            return;
        }
        let reach = self.reach();
        let range = (slot, Time(f64::NEG_INFINITY))..=(slot, Time(f64::INFINITY));
        let (mut passed, mut reached) = (0, 0);
        let mut unreached = Vec::new();
        for &key in self.playing.range(range) {
            let entry = &self.frames[&key];
            // Ahead of the nearest behind, from it on.
            let ahead = heads.partition_point(|&head| head < entry.till);
            if ahead != passed {
                (passed, reached) = (ahead, 0);
            }
            reached += entry.bytes;
            if ahead == 0 || reached > reach {
                unreached.push(key);
            }
        }
        for key in unreached {
            self.remove(key);
        }
    }

    /// The playheads playing in `slot`, the earliest first.
    fn heads_in(&self, slot: usize) -> Vec<f64> {
        let mut heads: Vec<f64> = (self.takers.values())
            .filter(|t| self.slot_of(t.made) == Some(slot))
            .filter_map(|t| Some(t.playing?.at))
            .collect();
        heads.sort_by(f64::total_cmp);
        heads
    }

    /// Whether the frames in `slot` that show from `till` on are kept, each
    /// decoded on from the one before, through to the one at `to`, those
    /// from each playhead playing there on to the next no more than
    /// `reach` bytes.
    fn kept_through(&self, slot: usize, mut till: f64, to: f64, reach: usize) -> bool {
        let heads = self.heads_in(slot);
        let (mut passed, mut reached) = (usize::MAX, 0);
        let start = Bound::Excluded((slot, Time(till - LONGEST_FRAME)));
        let end = Bound::Included((slot, Time(f64::INFINITY)));
        for (&(_, Time(pts)), entry) in self.frames.range((start, end)) {
            if entry.till <= till {
                continue;
            }
            if entry.from(pts) > till {
                return false;
            }
            let ahead = heads.partition_point(|&head| head < entry.till);
            if ahead != passed {
                (passed, reached) = (ahead, 0);
            }
            reached += entry.bytes;
            if reached > reach {
                return false;
            }
            if pts >= to {
                return true;
            }
            till = entry.till;
        }
        false
    }

    /// Of the takers but `taker` playing frames made as `made` at `rate` in
    /// front of its playhead at `now`: whether one does, and the furthest
    /// those not following one decoded to. Within `level` of it, the one
    /// opened later is in front.
    fn front(
        &self,
        taker: u64,
        made: Made,
        rate: f64,
        now: f64,
        level: f64,
    ) -> (bool, Option<f64>) {
        let (mut fronted, mut ahead) = (false, None::<f64>);
        for (&other, t) in &self.takers {
            let Some(playing) = t.playing.filter(|p| p.rate == rate && t.made == made) else {
                continue;
            };
            let on = playing.at - now;
            if other == taker || on < -level || (on <= level && other < taker) {
                continue;
            }
            fronted = true;
            if !t.following {
                ahead = Some(ahead.map_or(playing.ahead, |a| a.max(playing.ahead)));
            }
        }
        (fronted, ahead)
    }

    /// What wakes each taker that follows another but `taker`.
    fn bells_but(&mut self, taker: u64) -> Vec<Arc<dyn Bell>> {
        self.bells_where(|other| other != taker)
    }

    /// The bells of the takers `rung` picks, of those that still follow.
    fn bells_where(&mut self, rung: impl Fn(u64) -> bool) -> Vec<Arc<dyn Bell>> {
        self.bells.retain(|_, bell| bell.strong_count() > 0);
        (self.bells.iter())
            .filter(|&(&other, _)| rung(other))
            .filter_map(|(_, bell)| bell.upgrade())
            .collect()
    }

    /// The playheads of the takers playing, by the slot of their frames.
    fn playheads(&self) -> Vec<(usize, f64)> {
        (self.takers.values())
            .filter_map(|t| Some((self.slot_of(t.made)?, t.playing?.at)))
            .collect()
    }

    /// How much the frame at `pts` in `slot`, wanted as `stamp`, is wanted
    /// now, the takers playing at `playheads`. As its stamp says: one kept
    /// while playing less than one of a paused taker's latest seek, and
    /// one of a taker gone least. Or as one of a latest seek, where it's
    /// ahead of a playhead, the closer the more.
    fn rank(
        &self,
        stamp: Stamp,
        (slot, Time(pts)): (usize, Time),
        playheads: &[(usize, f64)],
    ) -> Rank {
        let tier = match self.takers.get(&stamp.taker) {
            Some(taker) => stamp.seek as i64 - taker.seek.max(stamp.seek) as i64,
            None => i64::MIN / 2,
        } - i64::from(stamp.playing);
        let stamped = Rank {
            tier,
            close: stamp.close,
        };
        (playheads.iter())
            .filter(|&&(at_slot, at)| at_slot == slot && pts >= at)
            .map(|&(_, at)| Rank {
                tier: 0,
                close: closeness(pts - at),
            })
            .fold(stamped, Rank::max)
    }

    /// The frames kept, the one wanted least first, the takers playing at
    /// `playheads`, as `rank` has them; of those wanted alike, the first.
    /// Each is ranked once, as letting go of frames ranks none again.
    fn least_first(
        &self,
        playheads: &[(usize, f64)],
    ) -> BinaryHeap<Reverse<(Rank, (usize, Time))>> {
        (self.frames.iter())
            .map(|(&key, entry)| Reverse((self.rank(entry.stamp, key, playheads), key)))
            .collect()
    }

    fn remove(&mut self, key: (usize, Time)) {
        if let Some(entry) = self.frames.remove(&key) {
            self.used -= entry.bytes;
            self.playing.remove(&key);
            self.gone.push(entry.picture);
        }
    }

    /// Have the frame kept at `key` wanted as `stamp` says.
    fn restamp(&mut self, key: (usize, Time), stamp: Stamp) {
        let Some(entry) = self.frames.get_mut(&key) else {
            return;
        };
        entry.stamp = stamp;
        if stamp.playing {
            self.playing.insert(key);
        } else {
            self.playing.remove(&key);
        }
    }

    fn keep(&mut self, slot: usize, decoded: Decoded, keeper: Keeper) -> bool {
        let stamp = keeper.stamp(decoded.pts);
        let key = (slot, Time(decoded.pts));
        let playheads = self.playheads();
        let rank = self.rank(stamp, key, &playheads);
        let from = decoded.after.map(|after| after + decoded.duration);
        if self.frames.contains_key(&key) {
            // The same frame, decoded again.
            let wanted = self.rank(self.frames[&key].stamp, key, &playheads);
            if rank > wanted {
                self.restamp(key, stamp);
            }
            let entry = self.frames.get_mut(&key).expect("there");
            entry.from = from.or(entry.from);
            return true;
        }
        let bytes = decoded.picture.bytes();
        if bytes > self.bound {
            return false;
        }
        if self.used + bytes > self.bound {
            let mut least = self.least_first(&playheads);
            while self.used + bytes > self.bound {
                match least.pop() {
                    Some(Reverse((least, key))) if least < rank => self.remove(key),
                    _ => return false,
                }
            }
        }
        self.used += bytes;
        if stamp.playing {
            self.playing.insert(key);
        }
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

    /// The time of the frame kept in `slot` an exact seek to `time` shows:
    /// the first that shows till past it, if the one before it doesn't.
    fn shown_at(&self, slot: usize, time: f64) -> Option<Time> {
        let start = Bound::Excluded((slot, Time(time - LONGEST_FRAME)));
        let end = Bound::Included((slot, Time(f64::INFINITY)));
        let (&(_, at), entry) =
            (self.frames.range((start, end))).find(|(_, entry)| entry.till > time)?;
        (entry.from(at.0) <= time).then_some(at)
    }

    /// The frame kept in `slot` at `at`, wanted now by `keeper`.
    fn use_frame(&mut self, slot: usize, at: Time, keeper: Keeper) -> Found {
        let stamp = keeper.stamp(at.0);
        let playheads = self.playheads();
        let rank = self.rank(stamp, (slot, at), &playheads);
        let wanted = self.rank(self.frames[&(slot, at)].stamp, (slot, at), &playheads);
        if rank > wanted {
            self.restamp((slot, at), stamp);
        }
        let entry = &self.frames[&(slot, at)];
        Found {
            pts: at.0,
            timestamp: entry.timestamp,
            picture: entry.picture.clone(),
        }
    }
}

/// For `taker`'s playhead, paused at `at` after its seek `seek`.
fn keeper_at(taker: u64, seek: u64, at: f64) -> Keeper {
    Keeper {
        taker,
        seek,
        around: at,
        playing: false,
    }
}

/// How a cache's bound grows with the players joined to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Growth {
    /// `CACHE_BYTES` for each: what they'd keep apart.
    Each,
    /// `CACHE_BYTES`, and half as much again for each after the first.
    #[cfg(test)]
    Half,
    /// `CACHE_BYTES` however many.
    #[cfg(test)]
    Fixed,
}

impl Growth {
    /// The bound of a cache `players` are joined to.
    pub fn bound(self, players: usize) -> usize {
        match self {
            Growth::Each => CACHE_BYTES * players.max(1),
            #[cfg(test)]
            Growth::Half => CACHE_BYTES + CACHE_BYTES / 2 * players.saturating_sub(1),
            #[cfg(test)]
            Growth::Fixed => CACHE_BYTES,
        }
    }
}

/// Whether players of one file share a cache, and how it grows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sharing {
    pub shared: bool,
    pub growth: Growth,
}

impl Sharing {
    /// Each player a cache of its own.
    #[cfg(test)]
    pub const APART: Self = Self {
        shared: false,
        growth: Growth::Fixed,
    };
    /// One cache for the players of a file, `CACHE_BYTES` for each: the
    /// app's.
    pub const SHARED: Self = Self {
        shared: true,
        growth: Growth::Each,
    };
}

/// The caches of the files players are joined to, each with how many
/// players.
pub struct Files {
    state: parking_lot::Mutex<FilesState>,
}

struct FilesState {
    sharing: Sharing,
    caches: HashMap<String, (Weak<FrameCache>, usize)>,
    /// The caches of players of no file, or of one not shared.
    apart: Vec<Weak<FrameCache>>,
    /// How many bytes of frames they keep together, under no pressure.
    budget: usize,
    pressure: Pressure,
}

/// The app's.
#[cfg(not(test))]
static FILES: std::sync::LazyLock<Files> = std::sync::LazyLock::new(|| Files::new(Sharing::SHARED));

/// The app's files: in a test, its thread's, so that tests running at
/// once don't share a cache.
fn files() -> &'static Files {
    #[cfg(not(test))]
    return &FILES;
    #[cfg(test)]
    {
        thread_local! {
            static FILES: &'static Files = Box::leak(Box::new(Files::new(Sharing::SHARED)));
        }
        FILES.with(|files| *files)
    }
}

/// Tells takers apart; 0 is a cache's own one taker.
static TAKERS: AtomicU64 = AtomicU64::new(1);

/// How many times players were drawn, all together: when a cache's was
/// drawn last, by this count.
static DRAWS: AtomicU64 = AtomicU64::new(0);

/// How many bytes of frames all caches keep together, on a machine with
/// `memory` bytes of it: a quarter, and never less than one player's.
pub fn budget_of(memory: usize) -> usize {
    (memory / 4).max(CACHE_BYTES)
}

/// How many bytes of memory the machine has, as the system says.
pub fn machine_memory() -> usize {
    // SAFETY: plain questions of the system.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    let count = |n: libc::c_long| usize::try_from(n).unwrap_or(0);
    count(pages).saturating_mul(count(size))
}

/// How much the system wants its memory back, as it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

impl Pressure {
    /// How much of `budget` the caches keep under it: half at a warning, a
    /// quarter once it's critical.
    pub fn part(self, budget: usize) -> usize {
        match self {
            Pressure::Normal => budget,
            Pressure::Warning => budget / 2,
            Pressure::Critical => budget / 4,
        }
    }
}

/// Have the app's caches keep as much as the system's `pressure` lets
/// them.
pub fn pressure(pressure: Pressure) {
    files().set_pressure(pressure);
}

/// Have the caches this thread's players join keep `budget` bytes of
/// frames in all, for tests.
#[cfg(test)]
pub fn set_budget(budget: usize) {
    files().state.lock().budget = budget;
    files().balance();
}

/// What a cache wants of the budget: the bound its players would have it
/// keep alone; whether it takes frames for any of them, and plays for any;
/// and when it was drawn last, by the count of draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    pub bytes: usize,
    pub takes: bool,
    pub playing: bool,
    pub drawn: u64,
}

impl Want {
    /// How much it's wanted: one that takes frames more than one that
    /// doesn't, and of those one playing first, then one drawn later.
    fn rank(self) -> (bool, bool, u64) {
        (self.takes, self.playing, self.drawn)
    }
}

/// The bounds of the caches that `wants`, keeping `budget` bytes in all:
/// each the bound it wants where they fit, else as much as it wants, those
/// wanted most first, while the budget lasts. Of those wanted alike, the
/// first first.
pub fn share(budget: usize, wants: &[Want]) -> Vec<usize> {
    let all = (wants.iter()).fold(0usize, |all, want| all.saturating_add(want.bytes));
    if all <= budget {
        return wants.iter().map(|want| want.bytes).collect();
    }
    let mut order: Vec<usize> = (0..wants.len()).collect();
    order.sort_by_key(|&at| Reverse(wants[at].rank()));
    let mut bounds = vec![0; wants.len()];
    let mut left = budget;
    for at in order {
        bounds[at] = wants[at].bytes.min(left);
        left -= bounds[at];
    }
    bounds
}

/// Share players' caches as `sharing` says, for those this thread joins
/// from now on.
#[cfg(all(test, target_os = "macos"))]
pub fn set_sharing(sharing: Sharing) {
    files().state.lock().sharing = sharing;
}

/// A player's place in the cache of the file it plays: left once let go
/// of, the cache shrinking back.
pub struct Joined {
    pub cache: Arc<FrameCache>,
    pub taker: u64,
    /// The files whose budget it keeps within, if it does, and the file
    /// it's the cache of, if it's shared.
    files: Option<&'static Files>,
    file: Option<String>,
}

/// Join the cache of the file `file` names, of the app's files.
#[cfg(test)]
pub fn join(file: Option<String>) -> Joined {
    files().join(file)
}

/// What tells the file `source` is apart from others, to share its frame
/// cache by: its whole path, size and time of change, and the resolution
/// limit its frames are decoded at; none for a stream. Read from its disk,
/// which may keep whoever reads it waiting.
pub fn file_key(source: &Source, limit: Option<u32>) -> Option<String> {
    let Source::File(path) = source else {
        return None;
    };
    #[cfg(test)]
    held::reading(path);
    let path = std::fs::canonicalize(path).ok()?;
    let meta = std::fs::metadata(&path).ok()?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let limit = limit.unwrap_or(0);
    Some(format!(
        "{}\0{}\0{changed}\0{limit}",
        path.display(),
        meta.len()
    ))
}

/// A player's place in the frame cache of the file it plays, once it's
/// joined it: what tells the file apart is read from its disk
/// (`file_key`), which may keep whoever reads it waiting, so it's joined
/// on the player's decode thread, not where it's opened. Shared by the
/// player, its decode thread and its previews. Let go of, it's joined no
/// more.
pub struct Place {
    /// The files whose caches it joins: those of the thread it was made on.
    files: &'static Files,
    taker: u64,
    seat: parking_lot::Mutex<Seat>,
    /// Whether its cache let go of its frames since its player last
    /// asked, as its decode thread rested long.
    closed: AtomicBool,
}

enum Seat {
    /// Not joined yet: once it is, the cache takes frames made so for it,
    /// if it's to.
    Waiting(Option<Made>),
    Joined(Joined),
    Left,
}

impl Place {
    /// One not joined yet, of the files of this thread's app: in a test,
    /// its thread's.
    pub fn waiting() -> Self {
        Self {
            files: files(),
            taker: TAKERS.fetch_add(1, Atomic::Relaxed),
            seat: parking_lot::Mutex::new(Seat::Waiting(None)),
            closed: AtomicBool::new(false),
        }
    }

    /// One in `cache` alone, as its one taker.
    pub fn of_its_own(cache: Arc<FrameCache>) -> Self {
        Self::in_cache(cache, 0)
    }

    /// One in `cache` as `taker`, of no file.
    fn in_cache(cache: Arc<FrameCache>, taker: u64) -> Self {
        Self {
            files: files(),
            taker,
            seat: parking_lot::Mutex::new(Seat::Joined(Joined {
                cache,
                taker,
                files: None,
                file: None,
            })),
            closed: AtomicBool::new(false),
        }
    }

    /// One in `cache` as `taker`, for tests.
    #[cfg(test)]
    pub fn taking(cache: Arc<FrameCache>, taker: u64) -> Self {
        Self::in_cache(cache, taker)
    }

    /// Join the cache of the file `file` tells apart, unless one's joined
    /// or it's been let go of: `file` asked only then, and not with the
    /// cache held from the player, which asks for it.
    pub fn join(&self, file: impl FnOnce() -> Option<String>) {
        if !matches!(*self.seat.lock(), Seat::Waiting(_)) {
            return;
        }
        let joined = self.files.join_as(file(), self.taker);
        let mut seat = self.seat.lock();
        if let Seat::Waiting(takes) = *seat {
            if let Some(made) = takes {
                joined.cache.open_for(self.taker, made);
            }
            *seat = Seat::Joined(joined);
            drop(seat);
            if takes.is_some() {
                self.files.balance();
            }
            #[cfg(test)]
            crate::testing::changed();
            return;
        }
        // Let go of meanwhile: left again at once.
        drop(seat);
        drop(joined);
    }

    /// The cache it's joined, if it has, and isn't let go of.
    pub fn cache(&self) -> Option<Arc<FrameCache>> {
        match &*self.seat.lock() {
            Seat::Joined(joined) => Some(joined.cache.clone()),
            Seat::Waiting(_) | Seat::Left => None,
        }
    }

    /// Have the cache it joins take frames made as `made` for it from
    /// then on, or none: as its player would have it opened now.
    pub fn take_once_joined(&self, made: Option<Made>) {
        if let Seat::Waiting(takes) = &mut *self.seat.lock() {
            *takes = made;
        }
    }

    /// Who it takes frames as, in its cache.
    pub fn taker(&self) -> u64 {
        self.taker
    }

    /// Bound the caches of its files by their budget again, as its player
    /// is now wanted more, or less.
    pub fn balance(&self) {
        self.files.balance();
    }

    /// Have its cache let go of its frames, and take none for it till its
    /// player tells it to again: noted for the player once it has.
    pub fn close(&self) {
        if let Some(cache) = self.cache() {
            cache.close_for(self.taker);
            self.closed.store(true, Atomic::Release);
        }
    }

    /// Whether its cache let go of its frames, by `close`, since this was
    /// last asked.
    pub fn was_closed(&self) -> bool {
        self.closed.swap(false, Atomic::Acquire)
    }

    /// Leave the cache it joined, if it has, and join none from now on.
    pub fn leave(&self) {
        let seat = std::mem::replace(&mut *self.seat.lock(), Seat::Left);
        // Left outside the lock: leaving takes the cache's and the files'.
        drop(seat);
    }
}

/// Files whose keys a test holds being read (`hold`), as on a disk that
/// doesn't answer.
#[cfg(test)]
pub(crate) mod held {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Weak};
    use std::thread::{self, ThreadId};

    use parking_lot::Mutex;

    use crate::testing::Gate;

    static HELD: Mutex<Vec<Weak<Held>>> = Mutex::new(Vec::new());

    /// A file whose key is held being read, while the test has it.
    pub struct Held {
        path: PathBuf,
        by: ThreadId,
        /// Where its key's read on another thread than the one that held
        /// it, till it's open.
        pub gate: Gate,
        read_where_held: AtomicBool,
    }

    /// A hold on a file's key: let go of, its gate opens.
    pub struct Hold(Arc<Held>);

    impl std::ops::Deref for Hold {
        type Target = Held;

        fn deref(&self) -> &Held {
            &self.0
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            self.0.gate.open();
        }
    }

    /// Hold the key of the file at `path` being read on any thread but
    /// this one till the gate's open. Read on this thread, it isn't held,
    /// as this thread would wait on itself, but noted.
    pub fn hold(path: &Path) -> Hold {
        let held = Arc::new(Held {
            path: path.to_owned(),
            by: thread::current().id(),
            gate: Gate::default(),
            read_where_held: AtomicBool::new(false),
        });
        let mut all = HELD.lock();
        all.retain(|held| held.strong_count() > 0);
        all.push(Arc::downgrade(&held));
        Hold(held)
    }

    impl Held {
        /// Whether its key was read on the thread that held it.
        pub fn read_where_held(&self) -> bool {
            self.read_where_held.load(Ordering::Relaxed)
        }
    }

    /// The key of the file at `path` is read here.
    pub(super) fn reading(path: &Path) {
        let held = (HELD.lock().iter())
            .filter_map(Weak::upgrade)
            .find(|held| held.path == path);
        let Some(held) = held else {
            return;
        };
        if held.by == thread::current().id() {
            held.read_where_held.store(true, Ordering::Relaxed);
        } else {
            held.gate.pass();
        }
    }
}

impl Files {
    /// None yet, shared as `sharing` says, within the machine's budget.
    pub fn new(sharing: Sharing) -> Self {
        #[cfg(not(test))]
        let budget = budget_of(machine_memory());
        #[cfg(test)]
        let budget = TEST_BUDGET;
        Self::with_budget(sharing, budget)
    }

    /// None yet, shared as `sharing` says, keeping `budget` bytes of
    /// frames in all.
    pub fn with_budget(sharing: Sharing, budget: usize) -> Self {
        Self {
            state: parking_lot::Mutex::new(FilesState {
                sharing,
                caches: HashMap::new(),
                apart: Vec::new(),
                budget,
                pressure: Pressure::Normal,
            }),
        }
    }

    /// Bound each cache players are joined to within the budget, as the
    /// system's pressure leaves it: each as it would be alone, where they
    /// fit; else those wanted least keep least (`share`).
    pub fn balance(&self) {
        let caches = {
            let mut state = self.state.lock();
            state.apart.retain(|cache| cache.strong_count() > 0);
            let caches: Vec<Arc<FrameCache>> = (state.caches.values())
                .map(|(cache, _)| cache)
                .chain(&state.apart)
                .filter_map(Weak::upgrade)
                .collect();
            let growth = state.sharing.growth;
            let wants: Vec<Want> = caches.iter().map(|cache| cache.want(growth)).collect();
            let bounds = share(state.pressure.part(state.budget), &wants);
            for ((cache, want), bound) in caches.iter().zip(&wants).zip(bounds) {
                cache.short.store(bound < want.bytes, Atomic::Relaxed);
                cache.set_bound(bound);
            }
            caches
        };
        // The last of one let go of outside the lock, with its frames.
        drop(caches);
    }

    /// Have its caches keep as much as the system's `pressure` lets them.
    pub fn set_pressure(&self, pressure: Pressure) {
        self.state.lock().pressure = pressure;
        self.balance();
    }

    /// Join the cache of the file `file` names, made for the first to
    /// join: one of its own where none's named, or caches aren't shared.
    /// Its bound grows with the players joined, as its sharing says.
    #[cfg(test)]
    pub fn join(&'static self, file: Option<String>) -> Joined {
        self.join_as(file, TAKERS.fetch_add(1, Atomic::Relaxed))
    }

    /// As `join`, as `taker`.
    fn join_as(&'static self, file: Option<String>, taker: u64) -> Joined {
        let joined = self.seat(file, taker);
        self.balance();
        joined
    }

    /// As `join_as`, its bound as yet as it was made.
    fn seat(&'static self, file: Option<String>, taker: u64) -> Joined {
        let mut state = self.state.lock();
        let sharing = state.sharing;
        let Some(file) = file.filter(|_| sharing.shared) else {
            let cache = Arc::new(FrameCache::new(CACHE_BYTES));
            state.apart.push(Arc::downgrade(&cache));
            return Joined {
                cache,
                taker,
                files: Some(self),
                file: None,
            };
        };
        let (weak, players) = state
            .caches
            .entry(file.clone())
            .or_insert_with(|| (Weak::new(), 0));
        let cache = weak.upgrade().unwrap_or_else(|| {
            *players = 0;
            Arc::new(FrameCache::new(CACHE_BYTES))
        });
        *weak = Arc::downgrade(&cache);
        *players += 1;
        cache.players.store(*players, Atomic::Relaxed);
        Joined {
            cache,
            taker,
            files: Some(self),
            file: Some(file),
        }
    }

    /// How many files have a cache players are joined to.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.state.lock().caches.len()
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        self.cache.close_for(self.taker);
        let Some(files) = self.files else {
            return;
        };
        if let Some(file) = self.file.take() {
            let mut state = files.state.lock();
            if let Some((_, players)) = state.caches.get_mut(&file) {
                *players = players.saturating_sub(1);
                self.cache.players.store((*players).max(1), Atomic::Relaxed);
                if *players == 0 {
                    state.caches.remove(&file);
                }
            }
        }
        files.balance();
    }
}

#[cfg(test)]
#[path = "tests/frame_cache.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/frame_cache_properties.rs"]
mod properties;
