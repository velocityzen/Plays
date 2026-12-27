//! Tools for tests that wait for other threads or stop them.
//!
//! A thread calls [`changed`] after each step. A test calls [`until`] with a
//! condition, which is examined again after each change. There is no time
//! limit, so a slow computer does not make a test fail.
//!
//! This module also has gates that stop a thread ([`Gate`]), child processes
//! ([`Ending`]), and folders that are removed after the test
//! ([`test_folder`]).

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

/// Tells all waiting tests that something has changed.
pub fn changed() {
    *CHANGES.lock() += 1;
    SAID_HERE.with(|said| said.set(said.get() + 1));
    CHANGED.notify_all();
}

/// Returns the number of changes so far, from all threads of the process.
pub fn changes() -> u64 {
    *CHANGES.lock()
}

/// Returns the number of changes that the current thread reported. Other tests
/// that run at the same time do not affect it.
pub fn changes_here() -> u64 {
    SAID_HERE.with(Cell::get)
}

/// Waits until the number of changes is different from `seen`, which is an
/// earlier result of [`changes`].
pub fn wait_for_change(seen: u64) {
    let mut changes = CHANGES.lock();
    while *changes == seen {
        CHANGED.wait(&mut changes);
    }
}

/// Waits until `done` returns `true`.
///
/// The function calls `done` immediately, and again after each change. If the
/// code under test does not report its last step with [`changed`], this can
/// wait forever.
pub fn until(mut done: impl FnMut() -> bool) {
    loop {
        let seen = changes();
        if done() {
            return;
        }
        wait_for_change(seen);
    }
}

/// The end of a child process, which a test can wait for.
///
/// A separate thread waits for the process and collects its output. It then
/// reports a change, so that [`until`] works.
pub struct Ending(Receiver<io::Result<Output>>);

impl Ending {
    /// Starts to wait for `child`.
    pub fn of(child: Child) -> Self {
        let (ended, ending) = mpsc::channel();
        thread::spawn(move || {
            // Sent before it's said, so the look the change brings finds it.
            ended.send(child.wait_with_output()).ok();
            changed();
        });
        Self(ending)
    }

    /// Returns the exit status and the output of the process, or `None` if it
    /// still runs.
    ///
    /// The result is available only once. All later calls return `None`. The
    /// output contains only the streams for which the child has a pipe.
    ///
    /// # Panics
    ///
    /// Panics if the system cannot wait for the process.
    pub fn output(&self) -> Option<Output> {
        let output = self.0.try_recv().ok()?;
        Some(output.expect("waiting for a child process"))
    }
}

/// The addresses of a test's servers holding the rest of a response back
/// now, once for each such response.
static HOLDING_BACK: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Marks a test server that holds back the rest of a response. The mark is
/// removed when this value is dropped.
pub struct HoldingBack(String);

impl HoldingBack {
    /// Marks the server at `address`, which has the form `host:port`, and
    /// reports a change.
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

/// Returns `true` if the server of `url` holds back the rest of a response
/// now.
pub fn holds_back(url: &str) -> bool {
    let holding = HOLDING_BACK.lock();
    holding.iter().any(|address| {
        url.split_once("://")
            .is_some_and(|(_, rest)| rest.starts_with(&format!("{address}/")))
    })
}

/// A place in the code where a test can stop threads.
///
/// A thread that calls [`pass`](Self::pass) waits until the test calls
/// [`open`](Self::open). A test can use this for slow work, such as reading
/// from a slow disk.
///
/// While a thread waits at the gate, its [`Work`] counts as settled. If the
/// gate stands for the work itself, create it with [`working`](Self::working).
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
    /// Creates a gate that is a part of the work. A thread that waits here is
    /// still busy, so its [`Work`] is not settled.
    pub fn working() -> Self {
        Self {
            working: true,
            ..Self::default()
        }
    }

    /// Waits until the gate is open. Returns immediately if it is open
    /// already.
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

    /// Opens the gate for all threads that wait now or come later.
    pub fn open(&self) {
        let mut state = self.state.lock();
        state.open = true;
        for work in state.holding.drain(..) {
            work.held.fetch_sub(1, Ordering::AcqRel);
        }
        self.opened.notify_all();
    }

    /// Returns the number of times that a thread came to the gate.
    pub fn reached(&self) -> usize {
        self.state.lock().reached
    }

    /// Waits until threads came to the gate at least `times` times in total.
    pub fn wait_reached(&self, times: usize) {
        until(|| self.reached() >= times);
    }
}

thread_local! {
    /// The work this thread does (`Work::set_current`), which a gate it comes
    /// to holds.
    static WORK: RefCell<Option<Arc<Work>>> = const { RefCell::new(None) };
}

/// Work on other threads that a test waits for before it advances its clock.
///
/// An example is the search of a player for the files next to its file. The
/// work is settled when it is done, or while a test holds one of its threads
/// at a [`Gate`].
pub struct Work {
    running: AtomicBool,
    /// How many threads doing it a test holds at a gate.
    held: AtomicUsize,
}

impl Work {
    /// Creates a value for work that has started.
    pub fn started() -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(true),
            held: AtomicUsize::new(0),
        })
    }

    /// Connects the current thread with this work. The gates that the thread
    /// comes to then hold this work.
    pub fn set_current(self: &Arc<Self>) {
        WORK.with(|work| *work.borrow_mut() = Some(Arc::clone(self)));
    }

    /// Returns the work of the current thread, or `None` if it has none.
    ///
    /// If the thread starts another thread for a part of the work, call
    /// [`set_current`](Self::set_current) on that thread with this value.
    pub fn current() -> Option<Arc<Self>> {
        WORK.with(|work| work.borrow().clone())
    }

    /// Marks the work as done and reports a change.
    pub fn done(&self) {
        self.running.store(false, Ordering::Release);
        changed();
    }

    /// Returns `true` if the test does not need to wait for this work, because
    /// it is done or a test holds it at a gate.
    pub fn settled(&self) -> bool {
        !self.running.load(Ordering::Acquire) || self.held.load(Ordering::Acquire) > 0
    }
}

/// A counter that tests can read, such as the number of waiting threads.
///
/// The code under test changes it through [`Counting`].
#[derive(Default)]
pub struct Count(AtomicU64);

impl Count {
    /// Returns the current count.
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

/// Returns the path of a folder that belongs to one test.
///
/// The path contains `name` and the id of the process, and is in the folder
/// `plays-tests` of the temporary folder. The folder does not exist yet, so
/// the test must create it. It is removed with its content when the thread of
/// the test ends.
pub fn test_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("{name}-{}", std::process::id()));
    remove_after_test(folder)
}

pub use test_folders::remove_after_test;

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

    /// Removes `folder` with its content now, and again when the current
    /// thread ends. Returns the path.
    ///
    /// Each test runs on its own thread, so the folder is removed even if the
    /// test fails.
    pub fn remove_after_test(folder: PathBuf) -> PathBuf {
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
