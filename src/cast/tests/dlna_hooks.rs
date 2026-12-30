//! A test's hooks into DLNA casting: a target that looks for a fake renderer
//! alone, and the time by which its sessions ask it where it is.

use std::net::SocketAddr;

use ::dlna::Browser;

use super::*;

/// A test's hooks: how much later it is each time a session looks.
pub(super) struct Hooked {
    now: Instant,
    pub(super) passes: Duration,
}

impl Default for Hooked {
    /// As long as it takes for the renderer to be asked each time: a test
    /// waits for what it says, not for the time to come.
    fn default() -> Self {
        Self {
            now: Instant::now(),
            passes: POLL,
        }
    }
}

impl Hooks for Hooked {
    fn now(&mut self) -> Instant {
        self.now += self.passes;
        self.now
    }
}

impl DlnaTarget {
    /// Look for the fake renderer that answers at `search`.
    pub fn start_at(search: SocketAddr) -> Self {
        let (browser, found) = Browser::start_at(search).expect("looking for the fake renderer");
        Self::with(browser, found, Bell::new().0).expect("a thread to keep what's found")
    }
}
