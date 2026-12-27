//! A test's hooks into AirPlay casting: fake receivers, as if found, and
//! the clock their sessions keep time by, which the test steps.

use super::*;

/// A test's hooks: its fakes, and their sessions' clock.
pub(crate) struct Hooked {
    clock: Clock,
    fakes: Vec<::airplay::Device>,
}

impl Default for Hooked {
    fn default() -> Self {
        Self {
            clock: Clock::system(),
            fakes: Vec::new(),
        }
    }
}

impl Hooks for Hooked {
    /// The test's fakes.
    fn found(&self) -> Vec<::airplay::Device> {
        self.fakes.clone()
    }

    /// The session going by the test's clock.
    fn connect(
        &self,
        receiver: &::airplay::Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
    ) -> ::airplay::Result<(VideoSession, Receiver<Event>)> {
        VideoSession::connect_with_clock(receiver, credentials, sender, self.clock.clone())
    }

    /// The one it was connected by.
    fn clock_of(session: &VideoSession) -> Clock {
        session.clock().clone()
    }
}

impl AirPlayTarget {
    /// These fake receivers, as if found.
    pub fn with(fakes: Vec<::airplay::Device>, pairings: Arc<Pairings>) -> Self {
        Self {
            browser: None,
            pairings,
            hls_only: Arc::default(),
            hooks: Hooked {
                clock: Clock::system(),
                fakes,
            },
        }
    }

    /// It gives HLS alone to the TVs `hls_only` has, and keeps there those
    /// that can't play a file as it is.
    pub fn hls_only(mut self, hls_only: Arc<HlsOnly>) -> Self {
        self.hls_only = hls_only;
        self
    }

    /// Its sessions keep time by `clock`, which the test steps.
    pub fn timed_by(mut self, clock: Clock) -> Self {
        self.hooks.clock = clock;
        self
    }
}
