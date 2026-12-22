#[cfg(any(test, feature = "testing"))]
use std::sync::Arc;
use std::sync::Weak;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// Where a player and its decoder read the time: the system's clock; the
/// UI executor's, which is the system's as the app runs, and in a test
/// moves on only as far as the test moves it; or, in a test, a time it
/// steps. Copies read the same time.
#[derive(Clone, Default)]
pub enum Time {
    #[default]
    System,
    #[cfg(any(test, feature = "testing"))]
    Executor(gpui::BackgroundExecutor),
    #[cfg(any(test, feature = "testing"))]
    Stepped(Arc<Stepped>),
}

/// A thread that waits for a time to come, for as long as the system's
/// clock takes to get there: woken as a stepped time steps, to look
/// again.
pub trait Wake: Send + Sync {
    fn wake(&self);
}

/// Those waiting on an executor's time, woken as a test moves its clock
/// (`executor_moved`).
#[cfg(any(test, feature = "testing"))]
static EXECUTOR_WAITING: Mutex<Vec<Weak<dyn Wake>>> = Mutex::new(Vec::new());

/// Wake those waiting on an executor's time: a test moved its clock.
#[cfg(any(test, feature = "testing"))]
pub fn executor_moved() {
    wake(&EXECUTOR_WAITING);
}

/// Wake those `waiting` still kept, and forget the rest.
#[cfg(any(test, feature = "testing"))]
fn wake(waiting: &Mutex<Vec<Weak<dyn Wake>>>) {
    let waiting: Vec<Arc<dyn Wake>> = {
        let mut waiting = waiting.lock();
        waiting.retain(|waiting| waiting.strong_count() > 0);
        waiting.iter().filter_map(Weak::upgrade).collect()
    };
    for waiting in waiting {
        waiting.wake();
    }
}

/// A time a test steps, and those to wake as it does.
#[cfg(any(test, feature = "testing"))]
pub struct Stepped {
    at: Mutex<Instant>,
    waiting: Mutex<Vec<Weak<dyn Wake>>>,
}

impl Time {
    /// The time a UI on `executor` goes by: as the app runs, the system's.
    #[cfg(not(any(test, feature = "testing")))]
    pub fn of(_executor: &gpui::BackgroundExecutor) -> Self {
        Self::System
    }

    /// The time a UI on `executor` goes by: in a test, the executor's,
    /// which moves on only as far as the test moves it.
    #[cfg(any(test, feature = "testing"))]
    pub fn of(executor: &gpui::BackgroundExecutor) -> Self {
        Self::Executor(executor.clone())
    }

    pub fn now(&self) -> Instant {
        match self {
            Self::System => Instant::now(),
            #[cfg(any(test, feature = "testing"))]
            Self::Executor(executor) => executor.now(),
            #[cfg(any(test, feature = "testing"))]
            Self::Stepped(stepped) => *stepped.at.lock(),
        }
    }

    /// When work begins or ends, to read what it costs: the system's
    /// clock, but on a time a test steps, that time, as a test slows work
    /// by stepping it. A UI test's executor moves its time only as far as
    /// the test moves it, which says nothing of what work takes.
    pub fn cost_now(&self) -> Instant {
        #[cfg(any(test, feature = "testing"))]
        if let Self::Stepped(stepped) = self {
            return *stepped.at.lock();
        }
        Instant::now()
    }

    /// Wake `waiting` each time a test moves it on, while it's kept. The
    /// system's clock moves on by itself.
    pub fn wakes(&self, waiting: Weak<dyn Wake>) {
        match self {
            Self::System => drop(waiting),
            #[cfg(any(test, feature = "testing"))]
            Self::Executor(_) => EXECUTOR_WAITING.lock().push(waiting),
            #[cfg(any(test, feature = "testing"))]
            Self::Stepped(stepped) => stepped.waiting.lock().push(waiting),
        }
    }

    /// A time that stands at `at` until it's stepped on.
    #[cfg(any(test, feature = "testing"))]
    pub fn stepped(at: Instant) -> Self {
        Self::Stepped(Arc::new(Stepped {
            at: Mutex::new(at),
            waiting: Mutex::new(Vec::new()),
        }))
    }

    /// Step it to `at`, a stepped time, and wake those waiting on it.
    #[cfg(any(test, feature = "testing"))]
    pub fn step_to(&self, at: Instant) {
        let Self::Stepped(stepped) = self else {
            panic!("only a stepped time steps");
        };
        *stepped.at.lock() = at;
        wake(&stepped.waiting);
    }

    /// Step it on by `by`, a stepped time.
    #[cfg(any(test, feature = "testing"))]
    pub fn step(&self, by: Duration) {
        self.step_to(self.now() + by);
    }

    /// Wait till it reads `until`, for a test's thread that takes that
    /// long: the system's time on its own, another as the test moves it
    /// on.
    #[cfg(any(test, feature = "testing"))]
    pub fn sleep_until(&self, until: Instant) {
        if let Self::System = self {
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
            return;
        }
        let alarm = Arc::new(Alarm::default());
        let waiting: Arc<dyn Wake> = alarm.clone();
        self.wakes(Arc::downgrade(&waiting));
        let mut rung = alarm.rung.lock();
        while self.now() < until {
            while !*rung {
                alarm.ringing.wait(&mut rung);
            }
            *rung = false;
        }
    }
}

/// What wakes a thread sleeping on a time a test moves on.
#[cfg(any(test, feature = "testing"))]
#[derive(Default)]
struct Alarm {
    rung: Mutex<bool>,
    ringing: parking_lot::Condvar,
}

#[cfg(any(test, feature = "testing"))]
impl Wake for Alarm {
    fn wake(&self) {
        *self.rung.lock() = true;
        self.ringing.notify_all();
    }
}

/// Playback clock for a single player.
///
/// It runs on its time (`Time`) between updates, at the player's speed,
/// and the audio mixer nudges it toward the position of the samples that
/// are actually being heard. That makes audio the master when a file has
/// sound and keeps video-only files on wall time. It reads no further than
/// the sound there is to hear (`run_until`): with none coming, it holds.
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
    /// As far as it runs on by itself, if there's such a time.
    until: Option<f64>,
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

    /// Media time at `at`, running from `anchor`, as far as it runs.
    fn at(&self, anchor: Instant, at: Instant) -> f64 {
        let on = self.base + at.saturating_duration_since(anchor).as_secs_f64() * self.rate;
        match self.until {
            // Set past it, it holds where it was set.
            Some(until) => on.min(until.max(self.base)),
            None => on,
        }
    }
}

/// Drift larger than this snaps the clock instead of easing it.
const SNAP_THRESHOLD: f64 = 0.08;
/// Fraction of the drift that is corrected on every audio callback.
const EASE: f64 = 0.15;

impl Default for Clock {
    /// On the system's time.
    fn default() -> Self {
        Self::new()
    }
}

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
                until: None,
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

    /// Run on by itself as far as `until` from now on, and hold there; or
    /// for as long as it runs. Held till now, it goes on from where it
    /// held; told a time it's past, it holds where it is.
    pub fn run_until(&self, until: Option<f64>) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        if let Some(anchor) = inner.anchor {
            let now = inner.at(anchor, at);
            let past = |until: Option<f64>| until.is_some_and(|until| now >= until);
            if past(inner.until) || past(until) {
                inner.base = now;
                // Nudged by the mixer meanwhile, it runs from then.
                inner.anchor = Some(at.max(anchor));
            }
        }
        inner.until = until;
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
#[path = "tests/clock_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/clock.rs"]
mod tests;
