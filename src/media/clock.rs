use std::sync::Weak;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// Where a player and its decoder read the time: the system's clock, or a
/// test's (`TestTime`). Copies read the same time.
#[derive(Clone, Default)]
pub enum Time {
    #[default]
    System,
    Test(TestTime),
}

/// A test's time: none outside tests.
#[cfg(not(test))]
#[derive(Clone)]
pub enum TestTime {}
#[cfg(test)]
pub use hooks::TestTime;

#[cfg(not(test))]
impl Hooks for TestTime {
    fn now(&self) -> Instant {
        match *self {}
    }

    fn cost_now(&self) -> Instant {
        match *self {}
    }

    fn wakes(&self, _waiting: Weak<dyn Wake>) {
        match *self {}
    }
}

/// What a test's time reads, and how it wakes those waiting on it.
trait Hooks: Sized {
    /// The time a UI on `executor` goes by, if not the system's.
    fn of(_executor: &gpui::BackgroundExecutor) -> Option<Self> {
        None
    }

    /// What it reads now.
    fn now(&self) -> Instant;

    /// When work begins or ends, to read what it costs.
    fn cost_now(&self) -> Instant;

    /// Wake `waiting` each time the test moves it on, while it's kept.
    fn wakes(&self, waiting: Weak<dyn Wake>);
}

/// A thread that waits for a time to come, for as long as the system's
/// clock takes to get there: woken as a stepped time steps, to look
/// again.
pub trait Wake: Send + Sync {
    fn wake(&self);
}

impl Time {
    /// The time a UI on `executor` goes by: as the app runs, the system's,
    /// and in a test, the executor's, which moves on only as far as the
    /// test moves it.
    pub fn of(executor: &gpui::BackgroundExecutor) -> Self {
        TestTime::of(executor).map_or(Self::System, Self::Test)
    }

    pub fn now(&self) -> Instant {
        match self {
            Self::System => Instant::now(),
            Self::Test(time) => time.now(),
        }
    }

    /// When work begins or ends, to read what it costs: the system's
    /// clock, but on a time a test steps, that time, as a test slows work
    /// by stepping it. A UI test's executor moves its time only as far as
    /// the test moves it, which says nothing of what work takes.
    pub fn cost_now(&self) -> Instant {
        match self {
            Self::System => Instant::now(),
            Self::Test(time) => time.cost_now(),
        }
    }

    /// Wake `waiting` each time a test moves it on, while it's kept. The
    /// system's clock moves on by itself.
    pub fn wakes(&self, waiting: Weak<dyn Wake>) {
        match self {
            Self::System => drop(waiting),
            Self::Test(time) => time.wakes(waiting),
        }
    }
}

/// Playback clock for a single player.
///
/// It runs on its time (`Time`) between updates, at the player's speed,
/// and the audio mixer nudges it toward the position of the samples that
/// are actually being heard. That makes audio the master when a file has
/// sound and keeps video-only files on wall time.
pub struct Clock {
    inner: Mutex<Inner>,
    time: Time,
}

struct Inner {
    /// Media time (seconds) at `anchor`.
    base: f64,
    /// When the clock is running, the instant `base` was recorded at.
    anchor: Option<Instant>,
    /// Media seconds a second: 1 at the media's own speed.
    rate: f64,
}

impl Inner {
    /// The time it reads at `at`, running on as it is; what it read when
    /// it was last set or started, for a moment before that.
    fn read_at(&self, at: Instant) -> f64 {
        match self.anchor {
            Some(anchor) => self.at(anchor, at),
            None => self.base,
        }
    }

    /// Media time at `at`, running from `anchor`.
    fn at(&self, anchor: Instant, at: Instant) -> f64 {
        self.base + at.saturating_duration_since(anchor).as_secs_f64() * self.rate
    }
}

/// Drift larger than this snaps the clock instead of easing it.
const SNAP_THRESHOLD: f64 = 0.08;
/// Fraction of the drift that is corrected on every audio callback.
const EASE: f64 = 0.15;

impl Clock {
    /// On the system's time.
    pub fn new() -> Self {
        Self::on(Time::System)
    }

    /// On `time`.
    pub fn on(time: Time) -> Self {
        Self {
            inner: Mutex::new(Inner {
                base: 0.0,
                anchor: None,
                rate: 1.0,
            }),
            time,
        }
    }

    /// The time it runs on.
    pub fn time(&self) -> &Time {
        &self.time
    }

    pub fn now(&self) -> f64 {
        let at = self.time.now();
        self.inner.lock().read_at(at)
    }

    /// `now`, unless another thread has the clock this moment: for the
    /// audio mixer, which mustn't wait.
    pub fn try_now(&self) -> Option<f64> {
        let at = self.time.now();
        self.inner.try_lock().map(|inner| inner.read_at(at))
    }

    pub fn start(&self) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        if inner.anchor.is_none() {
            inner.anchor = Some(at);
        }
    }

    pub fn pause(&self) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        inner.base = inner.read_at(at);
        inner.anchor = None;
    }

    /// Whether it's running: started, not paused since.
    pub fn is_running(&self) -> bool {
        self.inner.lock().anchor.is_some()
    }

    /// The time it reads `wait` from now, running on as it is.
    pub fn after(&self, wait: Duration) -> f64 {
        self.at(self.time.now() + wait)
    }

    /// The time it reads at `at`, running on as it is; what it read when
    /// it was last set or started, for a moment before that.
    pub fn at(&self, at: Instant) -> f64 {
        self.inner.lock().read_at(at)
    }

    /// Whether it's running faster than the media's own speed, as played
    /// at 2× or 4×.
    pub fn runs_fast(&self) -> bool {
        let inner = self.inner.lock();
        inner.anchor.is_some() && inner.rate > 1.0
    }

    /// How many media seconds it runs a second, while it runs.
    pub fn rate(&self) -> f64 {
        self.inner.lock().rate
    }

    /// Run at `rate` media seconds a second from now on.
    pub fn set_rate(&self, rate: f64) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        inner.base = inner.read_at(at);
        if inner.anchor.is_some() {
            inner.anchor = Some(at);
        }
        inner.rate = rate;
    }

    pub fn set(&self, time: f64) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        inner.base = time;
        if inner.anchor.is_some() {
            inner.anchor = Some(at);
        }
    }

    /// Ease toward `time`, the media time at `at` of sound heard
    /// elsewhere, however far it is: a device's clock jitters more than
    /// the mixer's, so it is never snapped to.
    pub fn ease_to(&self, time: f64, at: Instant) {
        let mut inner = self.inner.lock();
        let Some(anchor) = inner.anchor else {
            return;
        };
        let current = inner.at(anchor, at);
        inner.base = current + (time - current) * EASE;
        inner.anchor = Some(at);
    }

    /// Called by the audio mixer: `time` is the media time being heard at
    /// `at`. Not when another thread has the clock this moment: the mixer
    /// mustn't wait, and its next call nudges it.
    pub fn sync(&self, time: f64, at: Instant) {
        let Some(mut inner) = self.inner.try_lock() else {
            return;
        };
        let Some(anchor) = inner.anchor else {
            return;
        };
        let current = inner.at(anchor, at);
        let drift = time - current;
        inner.base = if drift.abs() > SNAP_THRESHOLD {
            time
        } else {
            current + drift * EASE
        };
        inner.anchor = Some(at);
    }
}

#[cfg(test)]
#[path = "tests/clock_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/clock.rs"]
mod tests;
