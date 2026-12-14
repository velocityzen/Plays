use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// Playback clock for a single player.
///
/// It runs on the system clock between updates, at the player's speed, and
/// the audio mixer nudges it toward the position of the samples that are
/// actually being heard. That makes audio the master when a file has sound
/// and keeps video-only files on wall time.
pub struct Clock {
    inner: Mutex<Inner>,
}

struct Inner {
    /// Media time (seconds) at `anchor`.
    base: f64,
    /// When the clock is running, the instant `base` was recorded at.
    anchor: Option<Instant>,
    /// Media seconds a second: 1 at the media's own speed.
    rate: f64,
    /// The time it reads in place of the system's, as a test steps it.
    #[cfg(test)]
    stepped: Option<Instant>,
}

impl Inner {
    /// The time now: the system's, or a test's.
    fn instant(&self) -> Instant {
        #[cfg(test)]
        if let Some(at) = self.stepped {
            return at;
        }
        Instant::now()
    }

    fn now(&self) -> f64 {
        self.read_at(self.instant())
    }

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
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                base: 0.0,
                anchor: None,
                rate: 1.0,
                #[cfg(test)]
                stepped: None,
            }),
        }
    }

    /// Read `at` as the time from now on, in place of the system's: for a
    /// test, which steps it as it goes.
    #[cfg(test)]
    pub fn step_to(&self, at: Instant) {
        self.inner.lock().stepped = Some(at);
    }

    pub fn now(&self) -> f64 {
        self.inner.lock().now()
    }

    /// `now`, unless another thread has the clock this moment: for the
    /// audio mixer, which mustn't wait.
    pub fn try_now(&self) -> Option<f64> {
        self.inner.try_lock().map(|inner| inner.now())
    }

    pub fn start(&self) {
        let mut inner = self.inner.lock();
        if inner.anchor.is_none() {
            inner.anchor = Some(inner.instant());
        }
    }

    pub fn pause(&self) {
        let mut inner = self.inner.lock();
        inner.base = inner.now();
        inner.anchor = None;
    }

    /// Whether it's running: started, not paused since.
    pub fn is_running(&self) -> bool {
        self.inner.lock().anchor.is_some()
    }

    /// The time it reads `wait` from now, running on as it is.
    pub fn after(&self, wait: Duration) -> f64 {
        let inner = self.inner.lock();
        inner.read_at(inner.instant() + wait)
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
        let mut inner = self.inner.lock();
        inner.base = inner.now();
        if inner.anchor.is_some() {
            inner.anchor = Some(inner.instant());
        }
        inner.rate = rate;
    }

    pub fn set(&self, time: f64) {
        let mut inner = self.inner.lock();
        inner.base = time;
        if inner.anchor.is_some() {
            inner.anchor = Some(inner.instant());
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
#[path = "tests/clock.rs"]
mod tests;
