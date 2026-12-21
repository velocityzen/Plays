//! What the frame caches tell a test, and what a test asks of them: a
//! thread's own files and budget, how often it locks a cache, files whose
//! keys are held being read, and what a test reads and does to a cache.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread::{self, ThreadId};

use parking_lot::Mutex;

use super::*;
use crate::testing::Gate;

/// How many bytes of frames all caches keep together in a test: as much as
/// its caches would keep alone, whatever the machine it runs on has.
pub const TEST_BUDGET: usize = 64 * CACHE_BYTES;

thread_local! {
    /// The files this thread's players join, so that tests running at once
    /// don't share a cache.
    static FILES: &'static Files = Box::leak(Box::new(Files::new(Sharing::SHARED)));
    /// How many times this thread took a cache's lock.
    static LOCKS: Cell<usize> = const { Cell::new(0) };
}

/// A test's hooks.
pub struct Hooked;

impl Hooks for Hooked {
    fn files() -> &'static Files {
        FILES.with(|files| *files)
    }

    fn budget() -> usize {
        TEST_BUDGET
    }

    fn locking() {
        LOCKS.with(|locks| locks.set(locks.get() + 1));
    }

    fn reading_key(path: &Path) {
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

/// How many times this thread took a cache's lock so far.
pub fn locks_here() -> usize {
    LOCKS.with(Cell::get)
}

/// Have the caches this thread's players join keep `budget` bytes of
/// frames in all.
pub fn set_budget(budget: usize) {
    files().state.lock().budget = budget;
    files().balance();
}

/// Share players' caches as `sharing` says, for those this thread joins
/// from now on.
#[cfg(target_os = "macos")]
pub fn set_sharing(sharing: Sharing) {
    files().state.lock().sharing = sharing;
}

/// Join the cache of the file `file` names, of this thread's files.
pub fn join(file: Option<String>) -> Joined {
    files().join(file)
}

static HELD: Mutex<Vec<Weak<Held>>> = Mutex::new(Vec::new());

/// A file whose key is held being read, while the test has it.
pub struct Held {
    path: PathBuf,
    by: ThreadId,
    /// Where its key's read on another thread than the one that held it,
    /// till it's open.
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

/// Hold the key of the file at `path` being read on any thread but this
/// one till the gate's open, as on a disk that doesn't answer. Read on
/// this thread, it isn't held, as this thread would wait on itself, but
/// noted.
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

impl FrameCache {
    /// Take frames made as `made` from now on, for the one taker of a
    /// cache of its own.
    pub fn open(&self, made: Made) {
        self.open_for(0, made);
    }

    /// Let go of every frame, whichever taker's, and take none till a
    /// taker opens it again.
    pub fn close(&self) {
        let mut kept = self.lock();
        kept.takers.clear();
        kept.clear();
        self.takes.store(false, Atomic::Relaxed);
    }

    /// The frame an exact seek to `time` shows, if it's kept, made as
    /// `made`: wanted now as the playhead of the seek numbered `seek`, of
    /// the one taker.
    pub fn find(&self, made: Made, time: f64, seek: u64) -> Option<Found> {
        self.find_for(0, made, time, seek)
    }

    /// Whether `taker` takes frames now, and at what speed it plays, if
    /// it does.
    pub fn taker(&self, taker: u64) -> Option<Option<f64>> {
        let kept = self.lock();
        (kept.takers.get(&taker)).map(|t| t.playing.map(|playing| playing.rate))
    }

    /// Where a skip to `time`, `forward` or back, lands and the frame it
    /// shows there, if the keyframes around it are known and that frame
    /// is kept, as `find` has it: on `time` within `EXACT_SKIP` of the
    /// keyframe before it, else on that keyframe going back, the one after
    /// it going forward, or on `time` where there's none after it.
    pub fn land(&self, made: Made, time: f64, forward: bool, seek: u64) -> Option<(f64, Found)> {
        self.land_for(0, made, time, forward, seek)
    }

    /// The keyframes known, as a seek lands on them, with the next after
    /// each where it's known, of every pick.
    pub fn keyframes(&self) -> Vec<(f64, Option<f64>)> {
        let kept = self.lock();
        let mut keys: Vec<_> = (kept.keys.values())
            .flat_map(|keys| keys.iter().map(|(&Time(key), &next)| (key, next)))
            .collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        keys
    }

    /// How many bytes of frames it keeps.
    pub fn used(&self) -> usize {
        self.lock().used
    }

    /// Whether it keeps no frame.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many frames it has taken in all.
    pub fn taken(&self) -> u64 {
        self.taken.get()
    }
}

impl Growth {
    /// `CACHE_BYTES`, and half as much again for each after the first.
    pub const HALF: Self = Self {
        more: CACHE_BYTES / 2,
    };
    /// `CACHE_BYTES` however many.
    pub const FIXED: Self = Self { more: 0 };
}

impl Sharing {
    /// Each player a cache of its own.
    pub const APART: Self = Self {
        shared: false,
        growth: Growth::FIXED,
    };
}

impl Place {
    /// One in `cache` as `taker`.
    pub fn taking(cache: Arc<FrameCache>, taker: u64) -> Self {
        Self::in_cache(cache, taker)
    }
}

impl Files {
    /// Join the cache of the file `file` names, made for the first to
    /// join: one of its own where none's named, or caches aren't shared.
    /// Its bound grows with the players joined, as its sharing says.
    pub fn join(&'static self, file: Option<String>) -> Joined {
        self.join_as(file, TAKERS.fetch_add(1, Atomic::Relaxed))
    }

    /// How many files have a cache players are joined to.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.state.lock().caches.len()
    }
}
