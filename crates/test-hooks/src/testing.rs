//! What a test waits for is done on another thread: a decoder's, one a
//! test stops at a gate, or one waiting for a child process to end
//! (`Ending`). Each such thread says when it changed
//! something (`changed`), and a test waiting for a state (`until`) looks
//! again then, however long the machine takes, with no deadline.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::PathBuf;
use std::process::{Child, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use parking_lot::{Condvar, Mutex};

use crate::Counting;

/// How many changes there have been, in all the tests running.
static CHANGES: Mutex<u64> = Mutex::new(0);
static CHANGED: Condvar = Condvar::new();

thread_local! {
    /// How many changes this thread has said.
    static SAID_HERE: Cell<u64> = const { Cell::new(0) };
}

/// Say that something a test may wait for changed.
pub fn changed() {
    *CHANGES.lock() += 1;
    SAID_HERE.with(|said| said.set(said.get() + 1));
    CHANGED.notify_all();
}

/// How many changes there have been so far.
pub fn changes() -> u64 {
    *CHANGES.lock()
}

/// How many changes this thread has said so far: what it did, whatever
/// the tests running beside it do.
pub fn changes_here() -> u64 {
    SAID_HERE.with(Cell::get)
}

/// Once there has been a change since there were `seen`.
pub fn changed_since(seen: u64) {
    let mut changes = CHANGES.lock();
    while *changes == seen {
        CHANGED.wait(&mut changes);
    }
}

/// Once `done`, looked at now and again after each change.
pub fn until(mut done: impl FnMut() -> bool) {
    loop {
        let seen = changes();
        if done() {
            return;
        }
        changed_since(seen);
    }
}

/// A child process's end, as a change: a thread of its own waits for it,
/// reading what it writes, and says it ended, as nothing else does.
pub struct Ending(Receiver<io::Result<Output>>);

impl Ending {
    /// Wait for `child` to end.
    pub fn of(child: Child) -> Self {
        let (ended, ending) = mpsc::channel();
        thread::spawn(move || {
            // Sent before it's said, so the look the change brings finds it.
            ended.send(child.wait_with_output()).ok();
            changed();
        });
        Self(ending)
    }

    /// How it ended, and what it wrote, once it has: given once.
    pub fn output(&self) -> Option<Output> {
        let output = self.0.try_recv().ok()?;
        Some(output.expect("waiting for a child process"))
    }
}

/// The addresses of a test's servers holding the rest of a response back
/// now, once for each such response.
static HOLDING_BACK: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A test's server at `address` holds the rest of a response back while
/// it's kept.
pub struct HoldingBack(String);

impl HoldingBack {
    pub fn new(address: String) -> Self {
        HOLDING_BACK.lock().push(address.clone());
        changed();
        Self(address)
    }
}

impl Drop for HoldingBack {
    fn drop(&mut self) {
        let mut holding = HOLDING_BACK.lock();
        if let Some(at) = holding.iter().position(|address| *address == self.0) {
            holding.swap_remove(at);
        }
    }
}

/// Whether a test's server holds back the rest of `url` now.
pub fn holds_back(url: &str) -> bool {
    let holding = HOLDING_BACK.lock();
    holding.iter().any(|address| {
        url.split_once("://")
            .is_some_and(|(_, rest)| rest.starts_with(&format!("{address}/")))
    })
}

/// A place a thread stops at (`pass`) while a test holds it, till the test
/// lets it on (`open`): work held up, as on a slow disk, for as long as
/// the test wants, not for a time. The work of the thread held at it
/// (`Work::here`) is settled for now, unless the gate stands for the work
/// itself (`Gate::working`).
#[derive(Default)]
pub struct Gate {
    state: Mutex<Passing>,
    opened: Condvar,
    /// Whether a thread held at it is still at its work, as on a disk
    /// slow to answer, which the test's time waits for.
    working: bool,
}

#[derive(Default)]
struct Passing {
    open: bool,
    /// How many times a thread came to it.
    reached: usize,
    /// The work of the threads it holds, let go of as it opens.
    holding: Vec<Arc<Work>>,
}

impl Gate {
    /// One that stands for the work of the thread held at it: real work
    /// taking a while, which the test's time waits for.
    pub fn working() -> Self {
        Self {
            working: true,
            ..Self::default()
        }
    }

    /// Come to it, and go on once it's open: the work of this thread held
    /// meanwhile, unless the gate stands for it.
    pub fn pass(&self) {
        let work = Work::current().filter(|_| !self.working);
        let mut state = self.state.lock();
        state.reached += 1;
        if let Some(work) = work.filter(|_| !state.open) {
            work.held.fetch_add(1, Ordering::AcqRel);
            state.holding.push(work);
        }
        changed();
        while !state.open {
            self.opened.wait(&mut state);
        }
    }

    /// Let those at it and those to come go on.
    pub fn open(&self) {
        let mut state = self.state.lock();
        state.open = true;
        for work in state.holding.drain(..) {
            work.held.fetch_sub(1, Ordering::AcqRel);
        }
        self.opened.notify_all();
    }

    /// How many times a thread came to it.
    pub fn reached(&self) -> usize {
        self.state.lock().reached
    }

    /// Once a thread has come to it `times` in all.
    pub fn wait_reached(&self, times: usize) {
        until(|| self.reached() >= times);
    }
}

thread_local! {
    /// The work this thread does (`Work::here`), which a gate it comes to
    /// holds.
    static WORK: RefCell<Option<Arc<Work>>> = const { RefCell::new(None) };
}

/// Work on other threads that a test's time waits for before it moves
/// on, as it would go on meanwhile: a player's search for the files
/// beside its file, say. Settled once it's done, and for now while a test
/// holds a thread doing it at a gate: the test then has it go on when it
/// wants.
pub struct Work {
    running: AtomicBool,
    /// How many threads doing it a test holds at a gate.
    held: AtomicUsize,
}

impl Work {
    /// Work that has started.
    pub fn started() -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(true),
            held: AtomicUsize::new(0),
        })
    }

    /// Done on this thread from now on: a gate it comes to holds it.
    pub fn here(self: &Arc<Self>) {
        WORK.with(|work| *work.borrow_mut() = Some(Arc::clone(self)));
    }

    /// The work done on this thread, if any: for a thread it starts to do
    /// its part of it (`here`).
    pub fn current() -> Option<Arc<Self>> {
        WORK.with(|work| work.borrow().clone())
    }

    /// It's done.
    pub fn done(&self) {
        self.running.store(false, Ordering::Release);
        changed();
    }

    /// Whether it's done, or a test holds it at a gate for now: nothing
    /// for the test's time to wait for.
    pub fn settled(&self) -> bool {
        !self.running.load(Ordering::Acquire) || self.held.load(Ordering::Acquire) > 0
    }
}

/// A count of what a thread does that a test reads, such as how many
/// threads wait: kept where the code counts it (`Counting`), which
/// outside tests keeps nothing.
#[derive(Default)]
pub struct Count(AtomicU64);

impl Count {
    /// What it counts now.
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Counting for Count {
    fn up(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn down(&self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A folder of a test's own: `name` and the process's id in `plays-tests`
/// in the temp folder, with nothing in it yet. Nothing is left there
/// either: it goes, with all the test put in it, as the test ends.
pub fn test_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("{name}-{}", std::process::id()));
    gone_as_test_ends(folder)
}

pub use test_folders::gone_as_test_ends;

/// Folders of a test's own, removed as the test ends, whether it passed or
/// failed: as its thread ends, each test running on one of its own.
mod test_folders {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};

    thread_local! {
        /// The folders made for the test on this thread.
        static MADE: Made = const { Made(RefCell::new(Vec::new())) };
    }

    struct Made(RefCell<Vec<PathBuf>>);

    impl Drop for Made {
        fn drop(&mut self) {
            for folder in self.0.get_mut().drain(..) {
                remove(&folder);
            }
        }
    }

    /// `folder`, rid of what a run before left there, and removed with
    /// all in it as the test ends.
    pub fn gone_as_test_ends(folder: PathBuf) -> PathBuf {
        remove(&folder);
        MADE.with(|made| made.0.borrow_mut().push(folder.clone()));
        folder
    }

    fn remove(folder: &Path) {
        // Opened first, as a test may have shut it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).ok();
        }
        fs::remove_dir_all(folder).ok();
    }
}

#[cfg(test)]
#[path = "tests/testing.rs"]
mod tests;
