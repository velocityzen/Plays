//! The clocks of playback.
//!
//! A [`Clock`] holds the position of one player in its media. It runs on a
//! [`Time`], which is the clock of the system in the app. A test can use a
//! time that it moves itself.

#[cfg(any(test, feature = "testing"))]
use std::sync::Arc;
use std::sync::Weak;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// The source of time for a player and its decoder.
///
/// The app always uses the clock of the system. A test can use a time that
/// moves only when the test moves it. Clones read the same time.
#[derive(Clone, Default)]
pub enum Time {
    /// The clock of the system.
    #[default]
    System,
    /// The clock of a gpui executor. In a test, it moves only when the test
    /// moves it.
    #[cfg(any(test, feature = "testing"))]
    Executor(gpui::BackgroundExecutor),
    /// A time that a test moves in steps.
    #[cfg(any(test, feature = "testing"))]
    Stepped(Arc<Stepped>),
}

/// A thread that waits for a point in time.
///
/// The thread sleeps for as long as the clock of the system needs to get
/// there. If a test moves the time instead, [`wake`](Self::wake) tells the
/// thread to read the time again.
pub trait Wake: Send + Sync {
    /// Wakes the thread, so that it reads the time again.
    fn wake(&self);
}

/// Those waiting on an executor's time, woken as a test moves its clock
/// (`executor_moved`).
#[cfg(any(test, feature = "testing"))]
static EXECUTOR_WAITING: Mutex<Vec<Weak<dyn Wake>>> = Mutex::new(Vec::new());

/// Wakes all threads that wait on the time of an executor.
///
/// A test calls this after it moved the clock of its executor.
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

/// A time that a test moves in steps. Create it with [`Time::stepped`].
#[cfg(any(test, feature = "testing"))]
pub struct Stepped {
    at: Mutex<Instant>,
    waiting: Mutex<Vec<Weak<dyn Wake>>>,
}

impl Time {
    /// Returns the time for a UI that runs on `executor`, which is the clock
    /// of the system in the app.
    #[cfg(not(any(test, feature = "testing")))]
    pub fn of(_executor: &gpui::BackgroundExecutor) -> Self {
        Self::System
    }

    /// Returns the time for a UI that runs on `executor`. In a test, it moves
    /// only when the test moves it.
    #[cfg(any(test, feature = "testing"))]
    pub fn of(executor: &gpui::BackgroundExecutor) -> Self {
        Self::Executor(executor.clone())
    }

    /// Returns the current time.
    pub fn now(&self) -> Instant {
        match self {
            Self::System => Instant::now(),
            #[cfg(any(test, feature = "testing"))]
            Self::Executor(executor) => executor.now(),
            #[cfg(any(test, feature = "testing"))]
            Self::Stepped(stepped) => *stepped.at.lock(),
        }
    }

    /// Returns the current time, to measure how long some work takes.
    ///
    /// This is the clock of the system, except on a stepped time, where a test
    /// simulates slow work with a step. The time of an executor cannot measure
    /// work, because it moves only when a test moves it.
    pub fn cost_now(&self) -> Instant {
        #[cfg(any(test, feature = "testing"))]
        if let Self::Stepped(stepped) = self {
            return *stepped.at.lock();
        }
        Instant::now()
    }

    /// Wakes `waiting` each time a test moves this time, for as long as
    /// `waiting` exists.
    ///
    /// This does nothing on the clock of the system, which moves by itself.
    pub fn register_wake(&self, waiting: Weak<dyn Wake>) {
        match self {
            Self::System => drop(waiting),
            #[cfg(any(test, feature = "testing"))]
            Self::Executor(_) => EXECUTOR_WAITING.lock().push(waiting),
            #[cfg(any(test, feature = "testing"))]
            Self::Stepped(stepped) => stepped.waiting.lock().push(waiting),
        }
    }

    /// Creates a time that stays at `at` until a test moves it.
    #[cfg(any(test, feature = "testing"))]
    pub fn stepped(at: Instant) -> Self {
        Self::Stepped(Arc::new(Stepped {
            at: Mutex::new(at),
            waiting: Mutex::new(Vec::new()),
        }))
    }

    /// Moves a stepped time to `at`, and wakes the threads that wait on it.
    ///
    /// # Panics
    ///
    /// Panics if this is not a stepped time.
    #[cfg(any(test, feature = "testing"))]
    pub fn step_to(&self, at: Instant) {
        let Self::Stepped(stepped) = self else {
            panic!("only a stepped time steps");
        };
        *stepped.at.lock() = at;
        wake(&stepped.waiting);
    }

    /// Moves a stepped time forward by `by`, and wakes the threads that wait
    /// on it.
    ///
    /// # Panics
    ///
    /// Panics if this is not a stepped time.
    #[cfg(any(test, feature = "testing"))]
    pub fn step(&self, by: Duration) {
        self.step_to(self.now() + by);
    }

    /// Blocks until this time reaches `until`.
    ///
    /// On the clock of the system, this sleeps. On any other time, it waits
    /// until a test moves the time far enough.
    #[cfg(any(test, feature = "testing"))]
    pub fn sleep_until(&self, until: Instant) {
        if let Self::System = self {
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
            return;
        }
        let alarm = Arc::new(Alarm::default());
        let waiting: Arc<dyn Wake> = alarm.clone();
        self.register_wake(Arc::downgrade(&waiting));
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

/// The playback position of one player.
///
/// The clock runs on its [`Time`], at the speed of the player. The audio mixer
/// regularly moves it toward the position that is heard, so the video follows
/// the audio. For a file without audio, the clock follows only its time.
///
/// The clock does not run past the sound that is queued.
/// [`run_until`](Self::run_until) sets this limit, and the clock holds when it
/// gets there.
pub struct Clock {
    inner: Mutex<Inner>,
    time: Time,
}

struct Inner {
    /// Media time (seconds) at `anchor`.
    base: f64,
    /// When the clock is running, the instant `base` was recorded at.
    anchor: Option<Instant>,
    /// Media seconds a second, as its player plays: 1 at the media's own
    /// speed.
    rate: f64,
    /// Media seconds a second now, as its sound is heard: more than `rate` in a
    /// pause that is skipped.
    pace: f64,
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
        let on = self.base + at.saturating_duration_since(anchor).as_secs_f64() * self.pace;
        match self.until {
            // Set past it, it holds where it was set.
            Some(until) => on.min(until.max(self.base)),
            None => on,
        }
    }

    /// From `at`, it runs at `pace`.
    fn set_pace(&mut self, pace: f64, at: Instant) {
        if pace == self.pace {
            return;
        }
        self.base = self.read_at(at);
        if self.anchor.is_some() {
            self.anchor = Some(at);
        }
        self.pace = pace;
    }
}

/// Drift larger than this snaps the clock instead of easing it.
const SNAP_THRESHOLD: f64 = 0.08;
/// Fraction of the drift that is corrected on every audio callback.
const EASE: f64 = 0.15;

impl Default for Clock {
    /// Creates a paused clock at 0 that runs on the clock of the system.
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    /// Creates a paused clock at 0 that runs on the clock of the system.
    pub fn new() -> Self {
        Self::on(Time::System)
    }

    /// Creates a paused clock at 0 that runs on `time`.
    pub fn on(time: Time) -> Self {
        Self {
            inner: Mutex::new(Inner {
                base: 0.0,
                anchor: None,
                rate: 1.0,
                pace: 1.0,
                until: None,
            }),
            time,
        }
    }

    /// Returns the time that the clock runs on.
    pub fn time(&self) -> &Time {
        &self.time
    }

    /// Returns the current media time in seconds.
    pub fn now(&self) -> f64 {
        let at = self.time.now();
        self.inner.lock().read_at(at)
    }

    /// Returns the current media time, or `None` if another thread uses the
    /// clock at this moment.
    ///
    /// The audio mixer uses this, because it must not wait.
    pub fn try_now(&self) -> Option<f64> {
        let at = self.time.now();
        self.inner.try_lock().map(|inner| inner.read_at(at))
    }

    /// Starts the clock at its current position. Does nothing if it already
    /// runs.
    pub fn start(&self) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        if inner.anchor.is_none() {
            inner.anchor = Some(at);
        }
    }

    /// Pauses the clock at its current position.
    pub fn pause(&self) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        inner.base = inner.read_at(at);
        inner.anchor = None;
    }

    /// Returns `true` if the clock was started and not paused after that.
    ///
    /// This is also `true` while the clock holds at the limit of
    /// [`run_until`](Self::run_until).
    pub fn is_running(&self) -> bool {
        self.inner.lock().anchor.is_some()
    }

    /// Returns the media time that the clock will show after `wait`, if
    /// nothing changes until then.
    pub fn after(&self, wait: Duration) -> f64 {
        self.at(self.time.now() + wait)
    }

    /// Returns the media time that the clock shows at the instant `at`.
    ///
    /// For an instant before the last change of the clock, this returns the
    /// media time of that change.
    pub fn at(&self, at: Instant) -> f64 {
        self.inner.lock().read_at(at)
    }

    /// Returns `true` if the clock runs, and now faster than the normal speed.
    pub fn runs_fast(&self) -> bool {
        let inner = self.inner.lock();
        inner.anchor.is_some() && inner.pace > 1.0
    }

    /// Returns the speed of the player in media seconds per second. The value is
    /// also valid while the clock is paused.
    ///
    /// The clock can run faster than this for a moment. See
    /// [`pace`](Self::pace).
    pub fn rate(&self) -> f64 {
        self.inner.lock().rate
    }

    /// Returns how fast the clock runs now, in media seconds per second. The
    /// value is also valid while the clock is paused.
    ///
    /// This is the [`rate`](Self::rate), and more while the player skips a pause
    /// in the sound.
    pub fn pace(&self) -> f64 {
        self.inner.lock().pace
    }

    /// Sets the media time where the clock holds, or `None` for no limit.
    ///
    /// If the clock was held at an earlier limit, it continues from there. If
    /// it is already past `until`, it holds at its current position.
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

    /// Sets the speed in media seconds per second, from now on.
    pub fn set_rate(&self, rate: f64) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        inner.set_pace(rate, at);
        inner.rate = rate;
    }

    /// From now on, the clock runs at `pace`, in media seconds per second. The
    /// [`rate`](Self::rate) of the player stays the same.
    ///
    /// The audio mixer uses this. If another thread uses the clock at this
    /// moment, this does nothing, because the mixer must not wait.
    pub fn try_set_pace(&self, pace: f64) {
        let at = self.time.now();
        if let Some(mut inner) = self.inner.try_lock() {
            inner.set_pace(pace, at);
        }
    }

    /// Moves the clock to the media time `time`. A running clock continues
    /// from there.
    pub fn set(&self, time: f64) {
        let at = self.time.now();
        let mut inner = self.inner.lock();
        inner.base = time;
        if inner.anchor.is_some() {
            inner.anchor = Some(at);
        }
    }

    /// Moves a running clock a part of the way toward `time`.
    ///
    /// `time` is the media time that another device plays at the instant `at`.
    /// Unlike [`sync`](Self::sync), this never jumps, because the reports of a
    /// device are less regular than those of the mixer.
    pub fn ease_to(&self, time: f64, at: Instant) {
        let mut inner = self.inner.lock();
        let Some(anchor) = inner.anchor else {
            return;
        };
        let current = inner.at(anchor, at);
        inner.base = current + (time - current) * EASE;
        inner.anchor = Some(at);
    }

    /// Aligns a running clock with the media time `time`, which is heard at
    /// the instant `at`. From then on, the clock runs at `pace`, in media seconds
    /// per second.
    ///
    /// The audio mixer calls this. A small difference is corrected in small
    /// steps, and a difference of more than 0.08 seconds at once. If another
    /// thread uses the clock at this moment, this does nothing, because the
    /// mixer must not wait. The next call then corrects the clock.
    pub fn sync(&self, time: f64, pace: f64, at: Instant) {
        let Some(mut inner) = self.inner.try_lock() else {
            return;
        };
        let Some(anchor) = inner.anchor else {
            return;
        };
        let current = inner.at(anchor, at);
        let drift = time - current;
        inner.pace = pace;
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
