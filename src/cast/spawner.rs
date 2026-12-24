//! Where work that waits on a device or the keychain is done, away from
//! the windows: on a thread of its own, as the app does it, or, in a test,
//! on the caller's thread at once, so it's done once the call returns and
//! the test has nothing to wait for.

use std::io;
use std::thread;

/// Where work is done.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Spawner {
    /// On a thread of its own, each piece of work.
    #[default]
    Threads,
    /// On the caller's thread, at once: for tests.
    #[cfg(test)]
    Here,
}

impl Spawner {
    /// Do `work`, on a thread named for `what` it does with the device
    /// called `name` (`decoders::thread_name`) where it goes on a thread.
    /// Where no thread can be had, it's dropped undone, and the error said.
    pub fn spawn(
        self,
        what: &str,
        name: &str,
        work: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        match self {
            #[cfg(test)]
            Self::Here => {
                work();
                Ok(())
            }
            Self::Threads => thread::Builder::new()
                .name(decoders::thread_name(what, name))
                .spawn(work)
                .map(drop),
        }
    }
}

#[cfg(test)]
#[path = "tests/spawner.rs"]
mod tests;
