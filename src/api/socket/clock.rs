//! The time the socket's waits and the command line go by: the system's,
//! or in tests one that moves only as the test steps it, so that what
//! waits on it waits for the test, however busy the machine is.
//!
//! A wait on the system's clock ends by a timeout `left` gives. One on a
//! stepped clock has none: it ends as the clock is stepped past it, and
//! what waits is woken then by the `alarm` it set, for as long as it
//! waits.

#[cfg(test)]
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The longest a wait is taken to be: one longer, as far as a clock goes,
/// lasts as long as it takes.
const LONGEST_WAIT: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);

/// What a wait goes by.
#[derive(Clone, Default)]
pub enum Clock {
    /// The system's.
    #[default]
    System,
    /// A test's, moved only as it steps it.
    #[cfg(test)]
    Stepped(Arc<Mutex<Stepped>>),
}

/// A stepped clock: where it is, where it started, and what to wake as
/// it's stepped to when, by each alarm's number.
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

/// An alarm set on a stepped clock: dropped, as its wait ends, it's
/// waited for no more, and wakes nothing.
#[must_use]
pub struct Alarm {
    #[cfg(test)]
    set: Option<(Arc<Mutex<Stepped>>, u64)>,
}

impl Clock {
    /// The time now.
    pub fn now(&self) -> Instant {
        match self {
            Self::System => Instant::now(),
            #[cfg(test)]
            Self::Stepped(stepped) => lock(stepped).now,
        }
    }

    /// When `wait` from now is up: a wait longer than a century is taken
    /// as one.
    pub fn after(&self, wait: Duration) -> Instant {
        self.now() + wait.min(LONGEST_WAIT)
    }

    /// How long a wait for `at` may last at most, as a timeout: on the
    /// system's clock till then, none on a stepped clock, as stepping it
    /// wakes the wait; once `at` is past, nothing.
    pub fn left(&self, at: Instant) -> Option<Duration> {
        match self {
            Self::System => Some(at.saturating_duration_since(Instant::now())),
            #[cfg(test)]
            Self::Stepped(stepped) => (lock(stepped).now >= at).then_some(Duration::ZERO),
        }
    }

    /// Call `wake` once a stepped clock is stepped to `at`, or at once if
    /// it's past, while the alarm is kept: what waits on it wakes. A wait
    /// on the system's clock ends by its timeout, so `wake` isn't called.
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

    /// Wait `wait`.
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
    /// A clock that stands where the system's is now, until stepped.
    pub fn stepped() -> Self {
        let now = Instant::now();
        Self::Stepped(Arc::new(Mutex::new(Stepped {
            now,
            started: now,
            alarms: Vec::new(),
            numbered: 0,
        })))
    }

    /// Step it to `at`, if that's later, waking what waits for that time
    /// or sooner, soonest first.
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

    /// Step it on by `by`.
    pub fn step(&self, by: Duration) {
        self.step_to(self.now() + by);
    }

    /// How far it has been stepped from where it started.
    pub fn stepped_by(&self) -> Duration {
        let held = lock(self.steps());
        held.now - held.started
    }

    /// Where it started.
    pub fn started(&self) -> Instant {
        lock(self.steps()).started
    }

    /// The soonest time something waits on it for, if anything does.
    pub fn soonest_alarm(&self) -> Option<Instant> {
        let held = lock(self.steps());
        held.alarms.iter().map(|(_, when, _)| *when).min()
    }

    /// The soonest time something waits on it for, waiting for something
    /// to, as long as that takes.
    pub fn waited_on(&self) -> Instant {
        loop {
            let seen = crate::testing::changes();
            if let Some(at) = self.soonest_alarm() {
                return at;
            }
            crate::testing::changed_since(seen);
        }
    }

    /// Step it to each time something waits on it for, as it waits for
    /// it, until `done`: done once what waits on it says it changed
    /// something as it ends (`testing::changed`).
    pub fn step_out(&self, done: impl Fn() -> bool) {
        loop {
            let seen = crate::testing::changes();
            if done() {
                return;
            }
            match self.soonest_alarm() {
                Some(at) => self.step_to(at),
                None => crate::testing::changed_since(seen),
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
