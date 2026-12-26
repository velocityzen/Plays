//! Threads that work on state they share with others, who go by what the
//! state says: whether a thread runs is kept there, under its lock
//! (`Runs`), and only the thread's end clears it (`Ended`), which comes
//! once all that its work held is let go of. So no thread says it's done
//! before it is, and none that ended writes over the one started after it.

#![forbid(unsafe_code)]

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

/// Which thread works on a state, if any: kept in that state, under its
/// lock.
#[derive(Debug, Default)]
pub struct Runs(Option<u64>);

impl Runs {
    /// Whether one does.
    pub fn any(&self) -> bool {
        self.0.is_some()
    }

    /// Start `work` on a thread called `name`, which works on the state
    /// from now on, in place of any before it. Once `work` is over, by a
    /// panic too, and all it held is let go of, `ended` is told so, the
    /// last the thread does: it's to lock the state, and give `end` what
    /// it's told. Under that same lock it can look for what was asked for
    /// since, and start again for it. If the thread doesn't start, nothing
    /// changes.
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

    /// The thread that says `ended` no longer works on the state. False
    /// where another was started in its place, which what the state says
    /// is about from then on.
    pub fn end<R>(&mut self, ended: &Ended<R>) -> bool {
        let last = self.0 == Some(ended.id);
        if last {
            self.0 = None;
        }
        last
    }
}

/// Start `work` on a thread called `name`, as `Runs::start` does, for a
/// state that says itself how far its one thread is: `ended` is to lock
/// it, and say there that it's over.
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

/// That a thread started here is over: made here alone, once all its work
/// held is let go of.
pub struct Ended<R> {
    id: u64,
    how: thread::Result<R>,
}

impl<R> Ended<R> {
    /// What its work returned, or, where that panicked, what it said.
    pub fn how(self) -> Result<R, String> {
        self.how.map_err(|panic| panic_message(&*panic).to_owned())
    }
}

/// What a caught `panic` said: its message, where it has one.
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
