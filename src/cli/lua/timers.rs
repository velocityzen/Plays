//! The functions `plays.after` and `plays.every`, which start timers.
//!
//! `plays.after` runs a function once after a number of seconds, and
//! `plays.every` runs it at an interval. Timers run only while the script
//! listens, never at the same time as other Lua code. A timer that is due
//! while a handler runs waits for the handler. If an interval timer misses
//! several runs, it runs once.
//!
//! A timer runs until its method `:cancel()` is called, also if the script
//! drops the timer object. The calls in a timer act on the window and block of
//! the script. A failure is printed to stderr. A script can have [`MAX_TIMERS`]
//! timers at the same time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{AnyUserData, Function, Lua, UserData, UserDataMethods};

use crate::api::socket::clock::Clock;

/// The highest number of timers that a script can have at the same time.
pub const MAX_TIMERS: usize = 1024;

/// A timer, as the script has it: `:cancel()` stops it.
struct Handle(Rc<Cell<bool>>);

impl UserData for Handle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("cancel", |_, handle, ()| {
            handle.0.set(true);
            Ok(())
        });
    }
}

/// A function to run once `due`, and then every `every`, if given.
struct Timer {
    function: Function,
    due: Instant,
    every: Option<Duration>,
    cancelled: Rc<Cell<bool>>,
}

/// The timers of a script, and their clock.
pub struct Timers {
    each: RefCell<Vec<Timer>>,
    clock: Clock,
}

impl Timers {
    /// Creates an empty set of timers that use `clock`.
    pub fn new(clock: Clock) -> Self {
        Self {
            each: RefCell::default(),
            clock,
        }
    }

    /// Starts a timer that calls `function` after `seconds`, and returns the
    /// timer object for the script.
    ///
    /// If `every` is `true`, the timer repeats at the same interval
    /// (`plays.every`). Otherwise it runs once (`plays.after`). It fails if
    /// `seconds` is negative or not a valid duration, or if the interval is 0.
    pub fn add(
        &self,
        lua: &Lua,
        (seconds, function): (f64, Function),
        every: bool,
    ) -> mlua::Result<AnyUserData> {
        let what = if every { "plays.every" } else { "plays.after" };
        let wait = Duration::try_from_secs_f64(seconds)
            .ok()
            .filter(|wait| !every || !wait.is_zero())
            .ok_or_else(|| mlua::Error::runtime(format!("{what} can't wait {seconds} seconds")))?;
        let cancelled = Rc::new(Cell::new(false));
        self.each.borrow_mut().push(Timer {
            function,
            due: self.clock.after(wait),
            every: every.then_some(wait),
            cancelled: cancelled.clone(),
        });
        lua.create_userdata(Handle(cancelled))
    }

    /// Forget those cancelled.
    fn forget_cancelled(&self) {
        self.each
            .borrow_mut()
            .retain(|timer| !timer.cancelled.get());
    }

    /// Returns the number of active timers.
    pub fn count(&self) -> usize {
        self.forget_cancelled();
        self.each.borrow().len()
    }

    /// Returns the time when the next timer is due, or `None` if there are no
    /// timers.
    pub fn next_due(&self) -> Option<Instant> {
        self.forget_cancelled();
        self.each.borrow().iter().map(|timer| timer.due).min()
    }

    /// Returns the function of the timer that is due first, or `None` if no
    /// timer is due at `now`.
    ///
    /// An interval timer gets its next time, and any other timer is removed.
    /// If an interval timer is late by more than its interval, the missed runs
    /// are skipped.
    pub fn take_due(&self, now: Instant) -> Option<Function> {
        self.forget_cancelled();
        let mut each = self.each.borrow_mut();
        let (at, _) = each
            .iter()
            .enumerate()
            .filter(|(_, timer)| timer.due <= now)
            .min_by_key(|(_, timer)| timer.due)?;
        let function = each[at].function.clone();
        match each[at].every {
            Some(every) => {
                let next = each[at].due + every;
                each[at].due = if next > now { next } else { now + every };
            }
            None => {
                each.remove(at);
            }
        }
        Some(function)
    }
}

#[cfg(test)]
#[path = "tests/timers.rs"]
mod tests;
