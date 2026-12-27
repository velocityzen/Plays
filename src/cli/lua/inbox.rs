//! The inbox of a script: everything that comes in while the script runs.
//!
//! One channel collects the events of Plays and the output of other programs
//! (`exec`), in the order in which they come. The inbox keeps them until the
//! script waits or listens.
//!
//! # Events
//!
//! Events come through their own connection, so that they do not delay calls.
//! The first call or wait of the script opens this connection. By default, the
//! script gets the events of all windows. With `-w`, it gets those of one
//! window. The position of a playing block and cues are sent only if a wait or
//! a handler asks for them. A cue can be in any window.
//!
//! A wait sees the events since the start of the last call before it. In a
//! handler, only the calls of that handler count. If there was no such call,
//! the wait sees the events since its own start, or in a handler since the
//! event of the handler. A mark from [`Inbox::mark`] sets a different start.
//!
//! The script gets each event once, in order. Events that a wait skips are
//! gone, also for the handlers. A script without handlers drops the events
//! that come while it listens.
//!
//! # End of the script
//!
//! The inbox also knows when the script ends, from `--for`. No wait is longer
//! than that. After that time, the script stops wherever it is.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use mlua::{HookTriggers, Lua};
use serde_json::Value;

use super::exec::Ran;
use super::stopping;
use crate::api::socket::Heard;
use crate::api::socket::client::{ANSWER_WAIT, Failure, Reading, Said};
use crate::api::socket::clock::Clock;

/// Something that came in for a script.
pub enum Came {
    /// A message from the event connection, or the reason that no more
    /// messages come.
    Said(Result<Said, Failure>),
    /// Something that a program did.
    Ran(Ran),
    /// The user pressed Ctrl-C (`stopping`). All waits end.
    Interrupted,
    /// The clock reached the end of a wait (`Clock::alarm`).
    Woken,
}

/// The next thing for a script that listens.
pub enum Next {
    /// An event, with its type and its payload.
    Event(String, Value),
    Ran(Ran),
}

/// What a script `--for` ended fails with, step after step.
const OVER: &str = "--for is up";

/// The answer to a request: its id, and what it comes to.
struct Answered {
    id: Value,
    answer: Result<Value, Failure>,
}

/// The inbox of a script. The module documentation explains which events a
/// wait sees.
pub struct Inbox {
    socket: Option<PathBuf>,
    /// Whose events: everything's, or a window's.
    heard: Heard,
    connection: Option<Reading>,
    /// Whether the connection closed, so nothing more comes on it.
    closed: bool,
    /// Whether Plays said it's quitting.
    quitting: bool,
    /// Whether where files are is heard too.
    positions: bool,
    /// How many events have been taken, or passed over: the next's place
    /// among all those heard, from 0.
    taken: u64,
    /// The place of the first event told after the last call began: a
    /// wait passes over those before it.
    call_began: u64,
    sender: Sender<Came>,
    receiver: Receiver<Came>,
    /// Events come, not taken yet, by type, with their payloads.
    events: VecDeque<(String, Value)>,
    /// What programs did, not taken yet.
    ran: VecDeque<Ran>,
    /// When the script ends, as `--for` says, if it does.
    ends: Option<Instant>,
    /// Whether `--for` ended it.
    over: bool,
    /// What its waits go by.
    clock: Clock,
}

impl Inbox {
    /// Creates an empty inbox.
    ///
    /// `socket` is the socket of the running Plays, and `heard` selects the
    /// events to receive. Waits use `clock`. The connection opens later, at
    /// the first call or wait.
    pub fn new(socket: Option<PathBuf>, heard: Heard, clock: Clock) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            socket,
            heard,
            connection: None,
            closed: false,
            quitting: false,
            positions: false,
            taken: 0,
            call_began: 0,
            sender,
            receiver,
            events: VecDeque::new(),
            ran: VecDeque::new(),
            ends: None,
            over: false,
            clock,
        }
    }

    /// Returns the current time of the clock of this inbox.
    pub fn now(&self) -> Instant {
        self.clock.now()
    }

    /// Returns the time that is `wait` from now, on the clock of this inbox.
    pub fn after(&self, wait: std::time::Duration) -> Instant {
        self.clock.after(wait)
    }

    /// Sets the time when the script ends (`--for`). `None` is no limit.
    pub fn end_at(&mut self, ends: Option<Instant>) {
        self.ends = ends;
    }

    /// Returns the time when the script ends (`--for`), or `None` if there is
    /// no limit.
    pub fn ends(&self) -> Option<Instant> {
        self.ends
    }

    /// Stops the script if the time of `--for` is over.
    ///
    /// It then returns an error, and Lua raises the same error again at each
    /// later step. A `pcall` in the script therefore cannot catch it.
    pub fn unless_over(&mut self, lua: &Lua) -> mlua::Result<()> {
        if self.ends.is_none_or(|ends| self.clock.now() < ends) {
            return Ok(());
        }
        self.over = true;
        lua.set_hook(HookTriggers::new().every_nth_instruction(1), |_, _| {
            Err(mlua::Error::runtime(OVER))
        })?;
        Err(mlua::Error::runtime(OVER))
    }

    /// Returns `true` if the script was stopped because the time of `--for`
    /// was over.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Removes the time limit. Call this before the `plays.on_stop` function
    /// runs, so that it can wait after the time of `--for`.
    pub fn remove_limit(&mut self) {
        self.ends = None;
    }

    /// `by`, or the script's end, if sooner.
    fn by(&self, by: Option<Instant>) -> Option<Instant> {
        [by, self.ends].into_iter().flatten().min()
    }

    /// Returns the sender through which the threads of a program report to
    /// this inbox.
    pub fn sender(&self) -> Sender<Came> {
        self.sender.clone()
    }

    /// Makes the next wait see only the events from now on. Call this at the
    /// start of each call of a command.
    ///
    /// If the event connection fails, the call continues. The next wait then
    /// reports the failure.
    pub fn hear_from_now(&mut self) {
        match self.mark() {
            Ok(now) => self.call_began = now,
            Err(failure) => log::debug!("can't hear events: {failure}"),
        }
    }

    /// Returns a mark for this moment.
    ///
    /// A wait with this mark sees the events that come after it. The mark is
    /// the position of the next event, counted from 0. This function first
    /// waits until all earlier events have arrived.
    pub fn mark(&mut self) -> Result<u64, Failure> {
        self.connect()?;
        let id = self.connection()?.hello()?;
        self.answer(&id)?;
        Ok(self.taken + self.events.len() as u64)
    }

    /// Asks Plays to also send the positions of playing blocks, from now on.
    pub fn hear_positions(&mut self) -> Result<(), Failure> {
        if !self.positions {
            self.connect()?;
            let heard = self.heard.clone();
            let id = self.connection()?.subscribe(heard, true)?;
            self.answer(&id)?;
            self.positions = true;
        }
        Ok(())
    }

    /// Sets the cue `name`, and returns the id of its block.
    ///
    /// Plays sends the event of the cue once, when the block reaches the time
    /// or the frame.
    pub fn cue(&mut self, name: &str) -> Result<String, Failure> {
        self.connect()?;
        let id = self.connection()?.cue(name)?;
        let set = self.answer(&id)?;
        Ok(set["block"].as_str().unwrap_or_default().to_owned())
    }

    /// The connection events come on, subscribed, unless it is already.
    fn connect(&mut self) -> Result<(), Failure> {
        if self.connection.is_some() {
            return Ok(());
        }
        let Some(path) = self.socket.as_deref() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no socket").into());
        };
        let sender = self.sender.clone();
        let connection = Reading::connect(path, move |said| sender.send(Came::Said(said)).is_ok())?;
        let subscribed = self
            .connection
            .insert(connection)
            .subscribe(self.heard.clone(), false);
        let answered = subscribed.and_then(|id| self.answer(&id));
        if answered.is_err() {
            self.connection = None;
        }
        answered.map(drop)
    }

    fn connection(&mut self) -> Result<&mut Reading, Failure> {
        self.connection.as_mut().ok_or(Failure::Closed)
    }

    /// The answer to the request with `id`, what comes meanwhile kept.
    fn answer(&mut self, id: &Value) -> Result<Value, Failure> {
        let by = self.clock.after(ANSWER_WAIT);
        loop {
            if self.closed {
                return Err(Failure::Closed);
            }
            let Some(came) = self.receive(Some(by)) else {
                return Err(Failure::TimedOut);
            };
            match self.keep(came)? {
                Some(answered) if answered.id == *id => return answered.answer,
                Some(answered) => log::debug!("an answer to another request: {}", answered.id),
                None => {}
            }
        }
    }

    /// Waits for the next event, and returns its type and its payload.
    ///
    /// Returns `None` if no event comes before `by` or before the end of the
    /// script. Without either limit, the wait is unlimited.
    pub fn next(&mut self, by: Option<Instant>) -> Result<Option<(String, Value)>, Failure> {
        self.connect()?;
        loop {
            if let Some(event) = self.events.pop_front() {
                self.taken += 1;
                return Ok(Some(event));
            }
            if self.closed {
                return Err(Failure::Closed);
            }
            let Some(came) = self.receive(self.by(by)) else {
                return Ok(None);
            };
            if let Some(answered) = self.keep(came)? {
                log::debug!("an answer to no request: {}", answered.id);
            }
        }
    }

    /// Returns `true` if the event connection is closed or Plays reported that
    /// it quits.
    pub fn plays_gone(&self) -> bool {
        self.closed || self.quitting
    }

    /// Drops the events before `mark`. Without a mark, drops the events from
    /// before the start of the last call.
    pub fn pass_over_told(&mut self, mark: Option<u64>) {
        let from = mark.unwrap_or(self.call_began);
        while self.taken < from && self.events.pop_front().is_some() {
            self.taken += 1;
        }
    }

    /// Waits for the next thing that a program does.
    ///
    /// Returns `None` if nothing comes before `by` or before the end of the
    /// script. Events that come during the wait are kept.
    pub fn next_ran(&mut self, by: Option<Instant>) -> Option<Ran> {
        loop {
            if let Some(ran) = self.ran.pop_front() {
                return Some(ran);
            }
            let came = self.receive(self.by(by))?;
            match self.keep(came) {
                Ok(Some(answered)) => log::debug!("an answer to no request: {}", answered.id),
                Ok(None) => {}
                Err(failure) => log::debug!("can't hear events: {failure}"),
            }
        }
    }

    /// Waits for the next event or program output while the script listens.
    ///
    /// Returns `None` if nothing comes before `by`. If `handlers` is `false`,
    /// the script has no handlers and events are dropped. A wait inside a
    /// handler sees the events after the event of that handler.
    pub fn next_listening(
        &mut self,
        by: Option<Instant>,
        handlers: bool,
    ) -> Result<Option<Next>, Failure> {
        if handlers {
            self.connect()?;
        }
        self.call_began = self.taken;
        loop {
            if !handlers {
                self.taken += self.events.len() as u64;
                self.events.clear();
            }
            if let Some(ran) = self.ran.pop_front() {
                return Ok(Some(Next::Ran(ran)));
            }
            if let Some((kind, payload)) = self.events.pop_front() {
                self.taken += 1;
                return Ok(Some(Next::Event(kind, payload)));
            }
            if handlers && self.closed {
                return Err(Failure::Closed);
            }
            let Some(came) = self.receive(by) else {
                return Ok(None);
            };
            match self.keep(came) {
                Ok(Some(answered)) => log::debug!("an answer to no request: {}", answered.id),
                Ok(None) => {}
                Err(failure) if handlers => return Err(failure),
                Err(failure) => log::debug!("can't hear events: {failure}"),
            }
        }
    }

    /// Waits until `until` or until the end of the script, whichever is first.
    ///
    /// What comes in during the wait is kept. Ctrl-C ends the wait early if
    /// the script catches it.
    pub fn sleep(&mut self, until: Instant) {
        let by = self.by(Some(until));
        while let Some(came) = self.receive(by) {
            match self.keep(came) {
                Ok(Some(answered)) => log::debug!("an answer to no request: {}", answered.id),
                Ok(None) => {}
                Err(failure) => log::debug!("can't hear events: {failure}"),
            }
        }
    }

    /// The next thing come, waiting for it until `by`, if given: none by
    /// then, though what came before is; none once Ctrl-C is caught.
    fn receive(&self, by: Option<Instant>) -> Option<Came> {
        let _alarm = by.map(|by| {
            let wake = self.sender.clone();
            self.clock
                .alarm(by, move || wake.send(Came::Woken).unwrap_or(()))
        });
        loop {
            if stopping::caught() {
                return None;
            }
            let came = match by.map(|by| self.clock.left(by)) {
                Some(Some(left)) => self.receiver.recv_timeout(left).ok(),
                // A stepped clock's alarm wakes it.
                Some(None) | None => self.receiver.recv().ok(),
            };
            // Woken by a Ctrl-C a stopping script's function doesn't heed,
            // or by the clock: what waits looks again.
            if !matches!(came, Some(Came::Interrupted | Came::Woken)) {
                return came;
            }
        }
    }

    /// Keep `came` until it's taken: an answer, though, by the id of its
    /// request, and why the connection says no more, if it doesn't.
    fn keep(&mut self, came: Came) -> Result<Option<Answered>, Failure> {
        match came {
            Came::Ran(ran) => self.ran.push_back(ran),
            Came::Interrupted | Came::Woken => {}
            Came::Said(Ok(Said::Event(kind, payload))) => {
                self.quitting |= kind == "app.quit";
                self.events.push_back((kind, payload));
            }
            Came::Said(Ok(Said::Answer(id, answer))) => return Ok(Some(Answered { id, answer })),
            Came::Said(Err(failure)) => {
                self.closed |= matches!(failure, Failure::Closed | Failure::Unreachable(_));
                return Err(failure);
            }
        }
        Ok(None)
    }
}
