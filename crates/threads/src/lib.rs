//! Tracks threads that work on shared state.
//!
//! A program often needs to know whether a background thread still runs. A
//! separate flag for this can disagree with the state that the thread works
//! on. This crate keeps the answer inside the state, under the same lock:
//!
//! - [`Runs`] is a field of the shared state. It records which thread works on
//!   it.
//! - [`Ended`] is the proof that a thread is over. Only this crate can create
//!   it, and only after the thread released everything that its work held.
//!
//! As a result, a thread is never reported as finished too early. A thread
//! that finishes late cannot overwrite the state of the thread that replaced
//! it.

#![forbid(unsafe_code)]

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

/// Records which thread works on a shared state, if any.
///
/// Keep this value inside the state, under the lock of the state.
#[derive(Debug, Default)]
pub struct Runs(Option<u64>);

impl Runs {
    /// Returns `true` if a thread works on the state.
    pub fn any(&self) -> bool {
        self.0.is_some()
    }

    /// Starts `work` on a new thread called `name`, and records it as the
    /// thread that works on the state. It replaces any earlier thread.
    ///
    /// The thread calls `ended` as its last action, after `work` returned or
    /// panicked and after everything that `work` held is released. In `ended`,
    /// lock the state and pass the value to [`end`](Self::end). Under the same
    /// lock, you can look for new requests and start another thread for them.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot start the thread. The
    /// record does not change in that case.
    pub fn start<R: 'static>(
        &mut self,
        name: String,
        work: impl FnOnce() -> R + Send + 'static,
        ended: impl FnOnce(Ended<R>) + Send + 'static,
    ) -> io::Result<JoinHandle<()>> {
        let (id, thread) = spawn(name, work, ended)?;
        self.0 = Some(id);
        Ok(thread)
    }

    /// Records that a thread is over.
    ///
    /// Returns `false` if another thread replaced it. In that case the state
    /// belongs to the newer thread, so do not change it.
    pub fn end<R>(&mut self, ended: &Ended<R>) -> bool {
        let last = self.0 == Some(ended.id);
        if last {
            self.0 = None;
        }
        last
    }
}

/// Starts `work` on a new thread called `name`, without a [`Runs`] record.
///
/// Use this function when the state itself records the progress of its only
/// thread. The thread calls `ended` as its last action, in the same way as
/// [`Runs::start`].
///
/// # Errors
///
/// Returns an error if the operating system cannot start the thread.
pub fn start<R: 'static>(
    name: String,
    work: impl FnOnce() -> R + Send + 'static,
    ended: impl FnOnce(Ended<R>) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    spawn(name, work, ended).map(|(_, thread)| thread)
}

/// The thread, and its number, which no other has.
fn spawn<R: 'static>(
    name: String,
    work: impl FnOnce() -> R + Send + 'static,
    ended: impl FnOnce(Ended<R>) + Send + 'static,
) -> io::Result<(u64, JoinHandle<()>)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let thread = thread::Builder::new().name(name).spawn(move || {
        // Taken by the call, so gone once it's back.
        let how = panic::catch_unwind(AssertUnwindSafe(work));
        ended(Ended { id, how });
    })?;
    Ok((id, thread))
}

/// Proof that a thread is over.
///
/// Only this crate creates this value, and only after the thread released
/// everything that its work held.
pub struct Ended<R> {
    id: u64,
    how: thread::Result<R>,
}

impl<R> Ended<R> {
    /// Returns the result of the work.
    ///
    /// # Errors
    ///
    /// Returns the panic message if the work panicked.
    pub fn how(self) -> Result<R, String> {
        self.how.map_err(|panic| panic_message(&*panic).to_owned())
    }
}

/// Returns the message of a caught panic, or a general text if the panic has
/// no message.
pub fn panic_message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("for no reason it gave")
}

#[cfg(test)]
#[path = "tests/threads.rs"]
mod tests;
