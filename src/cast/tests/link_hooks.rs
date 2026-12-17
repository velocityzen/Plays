//! A test's hooks into a block's link: it runs on gpui's background
//! executor, goes by the time the test moves on, and puts when a device
//! heard where it was on that time.

use super::*;

/// A test's hooks.
#[derive(Default)]
pub(crate) struct Hooked {
    /// When the device last said it heard where it was, and when that was
    /// on the test's time.
    heard: Option<(Instant, Instant)>,
}

impl Hooks for Hooked {
    /// On the executor, whose time the test moves on.
    fn apart(
        _name: String,
        executor: &BackgroundExecutor,
        link: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<Task<()>> {
        Ok(executor.spawn(link))
    }

    /// The time the test moves on.
    fn now(executor: &BackgroundExecutor) -> Instant {
        executor.now()
    }

    /// As long ago as by the system's, the first time it says so, and
    /// where that was each time after.
    fn heard_at(&mut self, at: Instant, now: Instant) -> Instant {
        match self.heard {
            Some((said, on_test)) if said == at => on_test,
            _ => {
                let ago = Instant::now().saturating_duration_since(at);
                let on_test = now.checked_sub(ago).unwrap_or(now);
                self.heard = Some((at, on_test));
                on_test
            }
        }
    }
}
