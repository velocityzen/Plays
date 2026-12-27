//! The clock that measures the waits of the socket and of the command line.
//!
//! The app uses the clock of the system. A test can use a stepped clock, whose
//! time changes only when the test steps it. The result of the test then does
//! not depend on the speed of the machine.
//!
//! On the system clock, a wait ends with a timeout ([`Clock::left`]). On a
//! stepped clock, it ends when an alarm wakes it ([`Clock::alarm`]). Code that
//! waits must therefore use both.

#[cfg(test)]
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The longest a wait is taken to be: one longer, as far as a clock goes,
/// lasts as long as it takes.
const LONGEST_WAIT: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);

/// A clock to measure waits with.
#[derive(Clone, Default)]
pub enum Clock {
    /// The clock of the system.
    #[default]
    System,
    /// A clock for tests, whose time changes only when the test steps it.
    #[cfg(test)]
    Stepped(Arc<Mutex<Stepped>>),
}

/// The state of a stepped clock: its time, its start, and the alarms that are
/// set.
#[cfg(test)]
pub struct Stepped {
    now: Instant,
    started: Instant,
    alarms: Vec<(u64, Instant, Wake)>,
    numbered: u64,
}

/// What an alarm wakes.
#[cfg(test)]
type Wake = Box<dyn FnOnce() + Send>;

/// An alarm on a stepped clock. Drop it when the wait ends, and it wakes
/// nothing anymore.
#[must_use]
pub struct Alarm {
    #[cfg(test)]
    set: Option<(Arc<Mutex<Stepped>>, u64)>,
}

impl Clock {
    /// Returns the current time.
    pub fn now(&self) -> Instant {
        match self {
            Self::System => Instant::now(),
            #[cfg(test)]
            Self::Stepped(stepped) => lock(stepped).now,
        }
    }

    /// Returns the time after `wait` from now. A wait of more than 100 years
    /// counts as 100 years.
    pub fn after(&self, wait: Duration) -> Instant {
        self.now() + wait.min(LONGEST_WAIT)
    }

    /// Returns the timeout for a wait until `at`. It is zero after `at`.
    ///
    /// On a stepped clock, it returns `None` before `at`, which means no
    /// timeout. An [`alarm`](Self::alarm) must end that wait.
    pub fn left(&self, at: Instant) -> Option<Duration> {
        match self {
            Self::System => Some(at.saturating_duration_since(Instant::now())),
            #[cfg(test)]
            Self::Stepped(stepped) => (lock(stepped).now >= at).then_some(Duration::ZERO),
        }
    }

    /// Calls `wake` when a stepped clock reaches `at`, or at once if it is
    /// past `at`.
    ///
    /// Keep the alarm for as long as you wait, because dropping it cancels the
    /// call. On the system clock, `wake` is never called, because the wait
    /// ends with the timeout from [`left`](Self::left).
    pub fn alarm(&self, at: Instant, wake: impl FnOnce() + Send + 'static) -> Alarm {
        match self {
            Self::System => {
                drop((at, wake));
                Alarm::none()
            }
            #[cfg(test)]
            Self::Stepped(stepped) => {
                let mut held = lock(stepped);
                if held.now >= at {
                    drop(held);
                    wake();
                    return Alarm::none();
                }
                held.numbered += 1;
                let number = held.numbered;
                held.alarms.push((number, at, Box::new(wake)));
                drop(held);
                crate::testing::changed();
                Alarm {
                    set: Some((Arc::clone(stepped), number)),
                }
            }
        }
    }

    /// Blocks the thread for the duration `wait`.
    pub fn sleep(&self, wait: Duration) {
        match self {
            Self::System => thread::sleep(wait),
            #[cfg(test)]
            Self::Stepped(_) => {
                let (woken, waiting) = std::sync::mpsc::channel();
                let _alarm = self.alarm(self.after(wait), move || woken.send(()).unwrap_or(()));
                waiting.recv().ok();
            }
        }
    }
}

impl Alarm {
    /// One that wakes nothing.
    fn none() -> Self {
        Self {
            #[cfg(test)]
            set: None,
        }
    }
}

#[cfg(test)]
impl Drop for Alarm {
    fn drop(&mut self) {
        if let Some((stepped, number)) = self.set.take() {
            lock(&stepped).alarms.retain(|(of, _, _)| *of != number);
        }
    }
}

#[cfg(test)]
impl Clock {
    /// Creates a stepped clock that starts at the current time of the system.
    pub fn stepped() -> Self {
        let now = Instant::now();
        Self::Stepped(Arc::new(Mutex::new(Stepped {
            now,
            started: now,
            alarms: Vec::new(),
            numbered: 0,
        })))
    }

    /// Moves the clock to `at`, unless it is already later. Alarms that are
    /// due wake in order of their times.
    pub fn step_to(&self, at: Instant) {
        let mut due = {
            let mut held = lock(self.steps());
            held.now = held.now.max(at);
            let now = held.now;
            let (due, later) = std::mem::take(&mut held.alarms)
                .into_iter()
                .partition(|(_, when, _)| *when <= now);
            held.alarms = later;
            due
        };
        due.sort_by_key(|(_, when, _)| *when);
        for (_, _, wake) in due {
            wake();
        }
    }

    /// Moves the clock forward by `by`.
    pub fn step(&self, by: Duration) {
        self.step_to(self.now() + by);
    }

    /// Returns how far the clock was moved since it was created.
    pub fn stepped_by(&self) -> Duration {
        let held = lock(self.steps());
        held.now - held.started
    }

    /// Returns the time at which the clock was created.
    pub fn started(&self) -> Instant {
        lock(self.steps()).started
    }

    /// Returns the time of the next alarm, or `None` if no alarm is set.
    pub fn soonest_alarm(&self) -> Option<Instant> {
        let held = lock(self.steps());
        held.alarms.iter().map(|(_, when, _)| *when).min()
    }

    /// Waits until an alarm is set, and returns the time of the next one.
    pub fn waited_on(&self) -> Instant {
        loop {
            let seen = crate::testing::changes();
            if let Some(at) = self.soonest_alarm() {
                return at;
            }
            crate::testing::wait_for_change(seen);
        }
    }

    /// Moves the clock from alarm to alarm until `done` returns `true`.
    ///
    /// If no alarm is set, it waits for a change. The code under test must
    /// therefore call `testing::changed` after the change that `done` looks
    /// for.
    pub fn step_out(&self, done: impl Fn() -> bool) {
        loop {
            let seen = crate::testing::changes();
            if done() {
                return;
            }
            match self.soonest_alarm() {
                Some(at) => self.step_to(at),
                None => crate::testing::wait_for_change(seen),
            }
        }
    }

    fn steps(&self) -> &Mutex<Stepped> {
        match self {
            Self::Stepped(stepped) => stepped,
            Self::System => panic!("only a stepped clock is stepped"),
        }
    }
}

/// `stepped`, locked, though a test failed holding it.
#[cfg(test)]
fn lock(stepped: &Mutex<Stepped>) -> std::sync::MutexGuard<'_, Stepped> {
    stepped.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "tests/clock.rs"]
mod tests;
