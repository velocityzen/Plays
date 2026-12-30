//! A cache of decoded frames, to show them again without decoding.
//!
//! While a player is paused, the cache keeps the frames around its playhead,
//! and [`Prefetch`](crate::decoder::Prefetch) adds more. A seek, step or drag
//! to one of these frames shows it immediately. When the player plays, its
//! frames are removed, unless another player of the same file can use them.
//!
//! # Shared caches
//!
//! All players of a file share one cache. A player has a [`Place`] in it, and
//! a number that identifies it there, the taker. The size limit of the cache
//! grows with the number of players.
//!
//! # Order of removal
//!
//! When the cache is full, it removes the least important frames. For each
//! player, frames from older seeks go first, and then the frames that are
//! furthest from the playhead. The age of a seek counts for each player
//! separately, so the seeks of one player do not remove the frames of another.
//! Frames that were made in another way, from another track or with other
//! colors, are kept separately.
//!
//! # Several players that play
//!
//! If several players of a file play at once, one of them can show the frames
//! that another decodes ([`FrameCache::follow`]). For this, the cache keeps
//! frames ahead of each playhead, up to half of the share of one player.
//! Frames that are behind every playhead or too far ahead are removed at once.
//! A player follows only a player in front of it, and decodes its own frames
//! again when there is none.
//!
//! # Search
//!
//! A search finds the same frame as an exact seek. This is the first frame
//! that ends after the requested time. The cache finds no frame if an earlier
//! one that belongs there can be missing. A search for a skip uses the
//! keyframes that the cache knows, so it lands in the same place as the
//! demuxer.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::ops::Bound;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as Atomic};
use std::sync::{Arc, Weak};

use super::decoder::{EXACT_SKIP, VideoFrame};
use super::picture::{Look, Picture};
use super::source::Source;
use test_hooks::{Count, Counting as _, Unhooked, changed};

/// The size in bytes of the frames that the cache keeps for one player.
///
/// This is enough for about 170 frames in 1080p, 40 in 4K, or 20 in 4K HDR.
pub const CACHE_BYTES: usize = 512 << 20;
/// The longest a frame shows, in seconds, as far back as one is looked
/// for from a time it may show at.
const LONGEST_FRAME: f64 = 1.0;

/// How a frame was made.
///
/// A player shows only cached frames that were made in the same way as its own
/// frames are now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Made {
    /// The number of the video track selection, as the decoder counts the
    /// selections.
    pub pick: u64,
    /// The settings for the conversion of the picture.
    pub look: Look,
}

/// A decoded frame to put into the cache.
pub struct Decoded {
    /// The media time of the frame, in seconds.
    pub pts: f64,
    /// The time of the frame in the time base of its stream, if it is known.
    pub timestamp: Option<i64>,
    /// The picture.
    pub picture: Picture,
    /// How long the frame shows, in seconds. A seek to a later time shows the
    /// next frame.
    pub duration: f64,
    /// The media time of the frame that was decoded directly before this one.
    ///
    /// `None` for the first frame after a seek.
    pub after: Option<f64>,
}

/// The player that a frame is kept for.
///
/// This decides how important the frame is. Frames of later seeks are more
/// important, and for the same seek, frames near the playhead are. A frame
/// that is kept during playback is important while it is ahead of a playhead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keeper {
    /// The number of the player in the cache.
    pub taker: u64,
    /// The serial of the seek of the player.
    pub seek: u64,
    /// The media time of the playhead, in seconds.
    pub around: f64,
    /// Whether the player plays. If it is `false`, the player is paused.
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

/// A frame that was found in the cache.
#[derive(Clone)]
pub struct Found {
    /// The media time of the frame, in seconds.
    pub pts: f64,
    /// The time of the frame in the time base of its stream, if it is known.
    pub timestamp: Option<i64>,
    /// The picture.
    pub picture: Picture,
}

impl Found {
    /// Returns the frame as a video frame for the seek `serial`.
    pub fn shown(self, serial: u64) -> VideoFrame {
        VideoFrame {
            pts: self.pts,
            timestamp: self.timestamp,
            serial,
            picture: self.picture,
            second_field: false,
            lead: false,
        }
    }
}

/// The state of a player that looks for a frame that another player decoded.
#[derive(Clone, Copy, Debug)]
pub struct Follow {
    /// The number of the player in the cache.
    pub taker: u64,
    /// How the player makes its frames.
    pub made: Made,
    /// The serial of the latest seek of the player.
    pub seek: u64,
    /// The media time of its playhead, in seconds.
    pub now: f64,
    /// Its speed in media seconds per second.
    pub rate: f64,
    /// The media time of the last frame that it queued, in seconds.
    pub after: f64,
    /// Whether the player already follows another one.
    pub following: bool,
}

/// The result of a search for a frame that another player decoded.
pub enum Followed {
    /// The next frame, which is in the cache.
    Frame(Found),
    /// The next frame is not ready yet. A player at the same position is about
    /// to decode it.
    Coming,
    /// There is no player to follow. The player must decode its own frames.
    NoneToFollow,
}

/// Something that wakes a player that follows another one.
pub trait Bell: Send + Sync {
    /// Wakes the player.
    fn ring(&self);
}

/// Ring each of `bells`.
fn ring(bells: Vec<Arc<dyn Bell>>) {
    for bell in bells {
        bell.ring();
    }
}

/// The cached frames of one file.
///
/// The cache keeps frames while its players are paused, and while they play
/// beside other players of the file.
pub struct FrameCache {
    kept: parking_lot::Mutex<Kept>,
    /// How many players it's the cache of.
    players: AtomicUsize,
    /// How many frames it has taken in all, for tests to tell it's being
    /// filled.
    taken: Count,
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

impl FrameCache {
    /// Hold its lock.
    fn lock(&self) -> Locked<'_> {
        Hooked::locking();
        Locked(Some(self.kept.lock()))
    }

    /// Creates an empty cache with a limit of `bound` bytes.
    ///
    /// It takes no frames until [`open_for`](Self::open_for) is called.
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
            taken: Count::default(),
            takes: AtomicBool::new(false),
            drawn: AtomicU64::new(0),
            short: AtomicBool::new(false),
        }
    }

    /// Returns `true` if more than one player uses the cache.
    pub fn shared(&self) -> bool {
        self.players.load(Atomic::Relaxed) > 1
    }

    /// Returns `true` if the cache takes frames for at least one player.
    pub fn takes(&self) -> bool {
        self.takes.load(Atomic::Relaxed)
    }

    /// Records that a player of this cache is drawn now.
    ///
    /// If all caches together need too much memory, those that were drawn last
    /// keep more.
    pub fn drawn_now(&self) {
        let draw = DRAWS.fetch_add(1, Atomic::Relaxed) + 1;
        self.drawn.store(draw, Atomic::Relaxed);
    }

    /// Returns `true` if the cache gets less memory than it wants, because all
    /// caches together need too much.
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

    /// Takes frames for the player `taker` from now on, if they are made as
    /// `made`.
    ///
    /// If the player made its frames in another way before, those frames are
    /// removed, unless another player still makes them so.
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

    /// Stops taking frames for the player `taker`.
    ///
    /// Its frames are removed, unless another player makes frames in the same
    /// way.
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

    /// Records that the player `taker` plays from the media time `at`, or that
    /// it is paused.
    ///
    /// `rate` is the speed in media seconds per second, or `None` for a pause.
    /// Call this also after a seek during playback, because the frames from
    /// before are then no longer ahead of the playhead.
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

    /// Removes all frames of all players.
    ///
    /// The cache still takes new frames, and still knows the keyframes.
    /// Players that follow another one are woken, so that they decode their
    /// own frames.
    #[cfg(any(test, feature = "testing", debug_assertions))]
    pub fn clear(&self) {
        let mut kept = self.lock();
        kept.let_go_of_all();
        let bells = kept.bells_where(|_| true);
        drop(kept);
        ring(bells);
    }

    /// Changes the limit to `bound` bytes, and removes the least important
    /// frames above it.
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

    /// Puts a frame into the cache for `keeper`, and returns whether the cache
    /// has it.
    ///
    /// `made` says how the frame was made. The cache refuses the frame if no
    /// player makes its frames in this way now. It also refuses the frame if
    /// there is only room for it without a frame that is at least as
    /// important.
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
        if keeps {
            self.taken.up();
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

    /// Records that a seek can land on the keyframe at the media time `key`.
    ///
    /// `next` is the time of the next such keyframe, or infinity if there is
    /// none. Use `None` if it is not known.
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

    /// Returns the frame that an exact seek to `time` shows, or `None` if it
    /// is not in the cache.
    ///
    /// `seek` is the serial of the seek of the player `taker`. The frame
    /// becomes as important as other frames of this seek.
    pub fn find_for(&self, taker: u64, made: Made, time: f64, seek: u64) -> Option<Found> {
        let mut kept = self.lock();
        let slot = kept.slot_of(made)?;
        kept.saw(taker, seek);
        let at = kept.shown_at(slot, time)?;
        Some(kept.use_frame(slot, at, keeper_at(taker, seek, at.0)))
    }

    /// Looks for the frame that comes after the last one that `follower`
    /// queued.
    ///
    /// `till` is the media time in seconds when that last frame ends. A player
    /// starts to follow only if a player in front of it has decoded enough
    /// frames. It then continues for as long as one plays in front of it and
    /// the next frame is in the cache.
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
            return Followed::NoneToFollow;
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
            _ => Followed::NoneToFollow,
        }
    }

    /// Sets the bell that wakes the player `taker` while it follows another
    /// one. Use `None` when it stops following.
    ///
    /// The bell rings when another player keeps a new frame during playback,
    /// starts, pauses or leaves.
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

    /// Returns where a skip to `time` lands, and the frame that shows there.
    ///
    /// The result is the same as that of the demuxer. The skip lands on `time`
    /// if a keyframe is at most 1 second before it. Otherwise it lands on the
    /// keyframe before `time`, or on the one after it if `forward` is `true`.
    /// Returns `None` if the cache does not know the keyframes around `time`
    /// or does not have the frame.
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

    /// Returns `true` if the cache has the frame that an exact seek to `time`
    /// shows, made as `made`.
    pub fn has(&self, made: Made, time: f64) -> bool {
        let kept = self.lock();
        kept.slot_of(made)
            .is_some_and(|slot| kept.shown_at(slot, time).is_some())
    }

    /// Returns the frame that an exact seek to `time` shows, and the media
    /// time when it ends.
    ///
    /// `pick` is the number of the video track selection. The frame can have
    /// any look, because a preview, which uses this, applies its own. The call
    /// does not change how important the frame is.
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

    /// Returns the parts of the time from `from` to `to` that have no frame in
    /// the cache, in order.
    ///
    /// Each part is a start and an end in seconds. If the cache takes no
    /// frames that are made as `made`, the result is the whole time.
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

    /// Returns the size of the cached frames and the limit, both in bytes.
    #[cfg(any(test, feature = "testing", debug_assertions))]
    pub fn usage(&self) -> (usize, usize) {
        let kept = self.lock();
        (kept.used, kept.bound)
    }

    /// Returns the number of frames in the cache.
    #[cfg(any(test, feature = "testing", debug_assertions))]
    pub fn len(&self) -> usize {
        self.lock().frames.len()
    }

    /// Returns the number of players that use the cache, which is at least 1.
    #[cfg(any(test, feature = "testing", debug_assertions))]
    pub fn players(&self) -> usize {
        self.players.load(Atomic::Relaxed)
    }
}

/// A test waiting for a cache to go (`testing::until`) looks again as it
/// goes, the last hold on it let go of on a thread whose last change was
/// said before.
impl Drop for FrameCache {
    fn drop(&mut self) {
        changed();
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

/// How the limit of a cache grows with the number of its players.
///
/// The limit for one player is [`CACHE_BYTES`]. Each further player adds a
/// fixed number of bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    more: usize,
}

impl Growth {
    /// Adds [`CACHE_BYTES`] for each player.
    pub const EACH: Self = Self { more: CACHE_BYTES };

    /// Returns the limit in bytes for a cache with `players` players. The
    /// limit for no players is the same as for one.
    pub fn bound(self, players: usize) -> usize {
        CACHE_BYTES + self.more * players.saturating_sub(1)
    }
}

/// Whether the players of a file share a cache, and how its limit grows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sharing {
    /// Whether the players of a file share one cache. If it is `false`, each
    /// player has its own.
    pub shared: bool,
    /// How the limit of a shared cache grows.
    pub growth: Growth,
}

impl Sharing {
    /// One cache for each file, with [`CACHE_BYTES`] for each player. The app
    /// uses this.
    pub const SHARED: Self = Self {
        shared: true,
        growth: Growth::EACH,
    };
}

/// The caches of all files that players use, with a common limit for their
/// memory.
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
static FILES: std::sync::LazyLock<Files> = std::sync::LazyLock::new(|| Files::new(Sharing::SHARED));

/// The app's files: in a test, its thread's (`Hooks::files`).
fn files() -> &'static Files {
    Hooked::files()
}

/// The hooks the frame caches call: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type Hooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What the frame caches tell a test, and ask of it.
trait Hooks {
    /// The files caches are joined from: the app's.
    fn files() -> &'static Files {
        &FILES
    }

    /// How many bytes of frames all caches keep together: what the
    /// machine has room for (`budget_of`).
    fn budget() -> usize {
        budget_of(machine_memory())
    }

    /// A cache's lock is taken on this thread.
    fn locking() {}

    /// The key of the file at `path` is to be read on this thread.
    fn reading_key(_path: &Path) {}
}

/// Tells takers apart; 0 is a cache's own one taker.
static TAKERS: AtomicU64 = AtomicU64::new(1);

/// How many times players were drawn, all together: when a cache's was
/// drawn last, by this count.
static DRAWS: AtomicU64 = AtomicU64::new(0);

/// Returns how many bytes all caches together can use on a machine with
/// `memory` bytes of memory.
///
/// This is a quarter of the memory, but at least [`CACHE_BYTES`].
pub fn budget_of(memory: usize) -> usize {
    (memory / 4).max(CACHE_BYTES)
}

/// Returns the size of the memory of this machine in bytes, or 0 if the system
/// does not say.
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

/// How urgently the system needs memory back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    /// There is enough memory.
    Normal,
    /// Memory becomes scarce.
    Warning,
    /// Memory is almost used up.
    Critical,
}

impl Pressure {
    /// Returns how much of `budget` the caches can use.
    ///
    /// This is everything normally, half after a warning, and a quarter in a
    /// critical state.
    pub fn part(self, budget: usize) -> usize {
        match self {
            Pressure::Normal => budget,
            Pressure::Warning => budget / 2,
            Pressure::Critical => budget / 4,
        }
    }
}

/// Limits the caches of the app according to the memory pressure of the
/// system.
pub fn pressure(pressure: Pressure) {
    files().set_pressure(pressure);
}

/// How much memory a cache wants, and what decides its priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// The limit in bytes that the cache has if there is enough memory.
    pub bytes: usize,
    /// Whether the cache takes frames for at least one player.
    pub takes: bool,
    /// Whether at least one of its players plays.
    pub playing: bool,
    /// When the cache was drawn last, as a count of all draws. A higher number
    /// is later.
    pub drawn: u64,
}

impl Want {
    /// How much it's wanted: one that takes frames more than one that
    /// doesn't, and of those one playing first, then one drawn later.
    fn rank(self) -> (bool, bool, u64) {
        (self.takes, self.playing, self.drawn)
    }
}

/// Returns the limit in bytes for each cache in `wants`, so that all together
/// use at most `budget` bytes.
///
/// If there is enough for all, each cache gets what it wants. Otherwise the
/// memory goes to the caches in order of priority, until nothing is left.
/// Caches that take frames come first, then those that play, and then those
/// that were drawn last. Caches with the same priority keep the order of
/// `wants`.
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

/// The membership of a player in a cache.
///
/// When this value is dropped, the player leaves the cache, and the limit of
/// the cache shrinks.
pub struct Joined {
    /// The cache.
    pub cache: Arc<FrameCache>,
    /// The number of the player in the cache.
    pub taker: u64,
    /// The files whose budget it keeps within, if it does, and the file
    /// it's the cache of, if it's shared.
    files: Option<&'static Files>,
    file: Option<String>,
}

/// Returns a key that identifies the file of `source`, so that its players can
/// share a cache.
///
/// The key contains the full path, the size and the time of the last change.
/// It also contains `limit`, the largest size that the frames are decoded at.
/// Returns `None` for a stream, and for a file that cannot be read.
///
/// This reads from the disk of the file, which can block.
pub fn file_key(source: &Source, limit: Option<u32>) -> Option<String> {
    let Source::File(path) = source else {
        return None;
    };
    Hooked::reading_key(path);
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

/// The place of a player in the cache of its file.
///
/// The player, its decode thread and its previews share it. The decode thread
/// joins the cache later, because [`file_key`] reads from the disk, which can
/// block. When the place is dropped, the player leaves the cache.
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
    /// Creates a place that has not joined a cache yet.
    pub fn waiting() -> Self {
        Self {
            files: files(),
            taker: TAKERS.fetch_add(1, Atomic::Relaxed),
            seat: parking_lot::Mutex::new(Seat::Waiting(None)),
            closed: AtomicBool::new(false),
        }
    }

    /// Creates a place in `cache` for a player that uses the cache alone.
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

    /// Joins the cache of the file whose key `file` returns.
    ///
    /// If `file` returns `None`, the player gets a cache of its own. The
    /// function is called only if the place has not joined a cache and was not
    /// left. Otherwise this does nothing.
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
            changed();
            return;
        }
        // Let go of meanwhile: left again at once.
        drop(seat);
        drop(joined);
    }

    /// Returns the cache, or `None` before the place joins one and after it is
    /// left.
    pub fn cache(&self) -> Option<Arc<FrameCache>> {
        match &*self.seat.lock() {
            Seat::Joined(joined) => Some(joined.cache.clone()),
            Seat::Waiting(_) | Seat::Left => None,
        }
    }

    /// Sets which frames the cache takes for this player when the place joins
    /// it. `None` means no frames.
    ///
    /// This does nothing after the place joined a cache.
    pub fn take_once_joined(&self, made: Option<Made>) {
        if let Seat::Waiting(takes) = &mut *self.seat.lock() {
            *takes = made;
        }
    }

    /// Returns the number of the player in its cache.
    pub fn taker(&self) -> u64 {
        self.taker
    }

    /// Divides the memory between the caches again.
    ///
    /// Call this when the player becomes more or less important, for example
    /// when it starts to play.
    pub fn balance(&self) {
        self.files.balance();
    }

    /// Removes the frames of the player from the cache, and stops taking new
    /// ones.
    ///
    /// [`take_closed`](Self::take_closed) then tells the player, which can open
    /// the cache again.
    pub fn close(&self) {
        if let Some(cache) = self.cache() {
            cache.close_for(self.taker);
            self.closed.store(true, Atomic::Release);
        }
    }

    /// Returns `true` if [`close`](Self::close) was called since the last call
    /// of this method, and resets this state.
    pub fn take_closed(&self) -> bool {
        self.closed.swap(false, Atomic::Acquire)
    }

    /// Leaves the cache. The place cannot join a cache after this.
    pub fn leave(&self) {
        let seat = std::mem::replace(&mut *self.seat.lock(), Seat::Left);
        // Left outside the lock: leaving takes the cache's and the files'.
        drop(seat);
    }
}

impl Files {
    /// Creates an empty set of caches with a memory limit that fits this
    /// machine.
    pub fn new(sharing: Sharing) -> Self {
        Self::with_budget(sharing, Hooked::budget())
    }

    /// Creates an empty set of caches that use at most `budget` bytes
    /// together.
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

    /// Divides the memory between the caches again, as [`share`] does.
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

    /// Limits the caches according to the memory pressure of the system.
    pub fn set_pressure(&self, pressure: Pressure) {
        self.state.lock().pressure = pressure;
        self.balance();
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

#[cfg(any(test, feature = "testing"))]
#[path = "tests/frame_cache_hooks.rs"]
pub mod hooks;

#[cfg(test)]
#[path = "tests/frame_cache.rs"]
pub mod tests;

#[cfg(test)]
#[path = "tests/frame_cache_properties.rs"]
mod properties;
