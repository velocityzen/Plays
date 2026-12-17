//! A test's time: its UI executor's, which moves on only as far as the
//! test moves it, or one it steps. And the threads waiting on either,
//! woken as the test moves it on.

use std::sync::Arc;

use super::*;

/// A test's time.
#[derive(Clone)]
pub enum TestTime {
    /// Its UI executor's.
    Executor(gpui::BackgroundExecutor),
    /// One it steps.
    Stepped(Arc<Stepped>),
}

impl Hooks for TestTime {
    fn of(executor: &gpui::BackgroundExecutor) -> Option<Self> {
        Some(Self::Executor(executor.clone()))
    }

    fn now(&self) -> Instant {
        match self {
            Self::Executor(executor) => executor.now(),
            Self::Stepped(stepped) => *stepped.at.lock(),
        }
    }

    /// The system's clock on an executor's time, which moves on only as
    /// far as the test moves it, and says nothing of what work takes. A
    /// stepped time's own, as a test slows work by stepping it.
    fn cost_now(&self) -> Instant {
        match self {
            Self::Executor(_) => Instant::now(),
            Self::Stepped(stepped) => *stepped.at.lock(),
        }
    }

    fn wakes(&self, waiting: Weak<dyn Wake>) {
        match self {
            Self::Executor(_) => EXECUTOR_WAITING.lock().push(waiting),
            Self::Stepped(stepped) => stepped.waiting.lock().push(waiting),
        }
    }
}

/// Those waiting on an executor's time, woken as a test moves its clock
/// (`executor_moved`).
static EXECUTOR_WAITING: Mutex<Vec<Weak<dyn Wake>>> = Mutex::new(Vec::new());

/// Wake those waiting on an executor's time: a test moved its clock.
pub fn executor_moved() {
    wake(&EXECUTOR_WAITING);
}

/// Wake those `waiting` still kept, and forget the rest.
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
pub struct Stepped {
    at: Mutex<Instant>,
    waiting: Mutex<Vec<Weak<dyn Wake>>>,
}

impl Time {
    /// A time that stands at `at` until it's stepped on.
    pub fn stepped(at: Instant) -> Self {
        Self::Test(TestTime::Stepped(Arc::new(Stepped {
            at: Mutex::new(at),
            waiting: Mutex::new(Vec::new()),
        })))
    }

    /// Step it to `at`, a stepped time, and wake those waiting on it.
    pub fn step_to(&self, at: Instant) {
        let Self::Test(TestTime::Stepped(stepped)) = self else {
            panic!("only a stepped time steps");
        };
        *stepped.at.lock() = at;
        wake(&stepped.waiting);
    }

    /// Step it on by `by`, a stepped time.
    pub fn step(&self, by: Duration) {
        self.step_to(self.now() + by);
    }

    /// Wait till it reads `until`, for a test's thread that takes that
    /// long: the system's time on its own, another as the test moves it
    /// on.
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
#[derive(Default)]
struct Alarm {
    rung: Mutex<bool>,
    ringing: parking_lot::Condvar,
}

impl Wake for Alarm {
    fn wake(&self) {
        *self.rung.lock() = true;
        self.ringing.notify_all();
    }
}
