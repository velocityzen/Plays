//! The second phase of a script, after its first run.
//!
//! A script with event handlers (`handlers`) or timers (`timers`) continues to
//! run after its last line. This module then runs each handler when its event
//! comes, and each timer when it is due. It also passes the output of detached
//! programs to their functions (`exec`). Only one of them runs at a time, in
//! the order of the inbox (`inbox`).
//!
//! The phase ends in one of these cases:
//!
//! - The script calls `plays.stop`, or the user presses Ctrl-C (`stopping`).
//! - The time of `--for`, counted from the start of the script, is over.
//! - No handler and no timer is left. The handler of a cue is left until the
//!   block reaches the cue.
//! - Plays quits, or the window of `-w` closes.

use std::cell::{Cell, RefCell};
use std::io;
use std::time::Duration;

use mlua::Lua;
use serde_json::Value;

use super::exec::{Programs, Ran};
use super::handlers::Handlers;
use super::inbox::{Inbox, Next};
use super::message;
use super::stopping;
use super::timers::Timers;
use super::waiting::POSITION;
use crate::api::Target;
use crate::api::events::cues::is_cue;
use crate::cli::{Done, Stop, show};

/// The limits of a script.
///
/// `at_most` is the longest time that the script can run, counted from its
/// start (`--for`). `fail_fast` is whether the first failure of a handler or a
/// timer ends the script (`--fail-fast`).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub at_most: Option<Duration>,
    pub fail_fast: bool,
}

/// Everything that the handlers and timers of a script need to run.
pub struct Listener<'a> {
    pub lua: &'a Lua,
    pub handlers: &'a Handlers,
    pub timers: &'a Timers,
    pub programs: &'a Programs,
    pub inbox: &'a RefCell<Inbox>,
    /// The window and block that calls act on. This is the target of the
    /// script or, while a handler runs, the target of its event.
    pub here: &'a RefCell<Target>,
    /// The id of the window of `-w`. The script ends when this window closes.
    /// `None` listens to all windows.
    pub window: Option<&'a str>,
    pub stopped: &'a Cell<Option<u8>>,
    /// Writes one line to stderr.
    pub say: &'a dyn Fn(&str) -> io::Result<()>,
    pub listening: Limits,
}

/// Runs the handlers, the timers and the output functions of a script until
/// the script ends.
///
/// Call this after the first run of the script. It returns immediately if the
/// script has no handlers and no timers. The module documentation lists what
/// ends the script.
pub fn listen(listener: &Listener) -> Done {
    let handlers = listener.handlers.close();
    let timers = listener.timers.count();
    if handlers == 0 && timers == 0 {
        return Ok(());
    }
    if listener.handlers.has_handler_for(POSITION) {
        listener.inbox.borrow_mut().hear_positions()?;
    }
    for cue in listener.handlers.cues() {
        let block = listener.inbox.borrow_mut().cue(&cue)?;
        listener.handlers.record_cue(&cue, block);
    }
    (listener.say)(&format!("{}; Ctrl-C to stop", going(handlers, timers)))?;
    let by = listener.inbox.borrow().ends();
    loop {
        if stopping::caught() {
            return Err(Stop::Exit(stopping::INTERRUPTED_STATUS));
        }
        // Those due by now, each once: one taking longer than its period
        // doesn't keep the rest waiting.
        let now = listener.inbox.borrow().now();
        while let Some(timer) = listener.timers.take_due(now) {
            let ran = listener.programs.part(|| timer.call(()));
            listener.ran("a timer", ran)?;
        }
        let due = listener.timers.next_due();
        let handlers = listener.handlers.count();
        let now = listener.inbox.borrow().now();
        if by.is_some_and(|by| by <= now) || (handlers == 0 && due.is_none()) {
            return Ok(());
        }
        let wake = [by, due].into_iter().flatten().min();
        let next = listener
            .inbox
            .borrow_mut()
            .next_listening(wake, handlers > 0)?;
        match next {
            Some(Next::Event(kind, payload)) => {
                if listener.hear(&kind, &payload)? {
                    return Ok(());
                }
            }
            Some(Next::Ran(ran)) => listener.take(ran)?,
            None => {}
        }
    }
}

/// What a script runs as it listens: `handlers` and `timers`, by how many.
fn going(handlers: usize, timers: usize) -> String {
    let some = |count: usize, what: &str| {
        let plural = if count == 1 { "" } else { "s" };
        format!("{count} {what}{plural}")
    };
    match (handlers, timers) {
        (_, 0) => format!("listening: {}", some(handlers, "handler")),
        (0, _) => format!("running: {}", some(timers, "timer")),
        _ => format!(
            "listening: {}, running: {}",
            some(handlers, "handler"),
            some(timers, "timer")
        ),
    }
}

impl Listener<'_> {
    /// Run the handlers for the event of type `kind` with `payload`, those
    /// for a cue once: whether listening's over, Plays quitting or the
    /// window heard closing. A block closing takes the cues on it, unrun.
    fn hear(&self, kind: &str, payload: &Value) -> Result<bool, Stop> {
        let handlers = self.handlers.for_kind(kind);
        if is_cue(kind) {
            self.handlers.spend(kind);
        }
        for handler in handlers {
            let ran = self
                .programs
                .part(|| super::handlers::call(self, payload, &handler));
            self.ran(&format!("a {kind} handler"), ran)?;
        }
        if kind == "block.closed" {
            let block = payload.get("block_id").map(show::text).unwrap_or_default();
            for cue in self.handlers.block_closed(&block) {
                (self.say)(&format!("plays: {cue}: the block closed before it"))?;
            }
        }
        let window = payload.get("window_id").map(show::text);
        let closed = kind == "window.closed" && window.as_deref() == self.window;
        Ok(kind == "app.quit" || closed)
    }

    /// Take in what a program did: a piece of its output handed to its
    /// function, if it has one.
    fn take(&self, ran: Ran) -> Done {
        let Some(call) = self.programs.take(ran) else {
            return Ok(());
        };
        let what = call.what().to_owned();
        let ran = self.programs.part(|| call.run(self.lua));
        self.ran(&what, ran)
    }

    /// What `what`, a handler, a timer or a function, running came to: its
    /// failure said, or with `--fail-fast` the script's; the script
    /// stopped, if it did.
    fn ran(&self, what: &str, ran: mlua::Result<()>) -> Done {
        if let Some(status) = self.stopped.get() {
            return Err(Stop::Exit(status));
        }
        if stopping::caught() {
            return Err(Stop::Exit(stopping::INTERRUPTED_STATUS));
        }
        // Ended by `--for`, as listening ends at once.
        if self.inbox.borrow().is_over() {
            return Ok(());
        }
        let Err(err) = ran else {
            return Ok(());
        };
        let why = format!("{what} failed: {}", message(&err));
        if self.listening.fail_fast {
            return Err(Stop::Script(why));
        }
        (self.say)(&format!("plays: {why}"))?;
        Ok(())
    }
}
