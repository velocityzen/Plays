//! Runs work that waits for a device or for the keychain, away from the
//! windows.
//!
//! In the app, each piece of work runs on its own thread. In a test, it can
//! run at once on the thread of the caller. The work is then done when the
//! call returns, and the test has nothing to wait for.

use std::io;
use std::thread;

/// Where work runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Spawner {
    /// On a new thread for each piece of work.
    #[default]
    Threads,
    /// On the thread of the caller, at once. This is for tests.
    #[cfg(test)]
    Here,
}

impl Spawner {
    /// Runs `work`.
    ///
    /// A new thread is named after the work and the device: `what` describes
    /// the work, and `name` is the name of the device.
    ///
    /// Returns an error if no thread can start. The work is then dropped and
    /// does not run.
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
