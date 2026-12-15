//! What comes to a script as it runs, in one channel, in the order it
//! comes, kept until the script takes it as it waits or listens: events,
//! and what its programs write and how they end (`exec`).
//!
//! Events come on a connection of their own, read on a thread of its own
//! and subscribed at the script's first call or wait, so calls and events
//! don't wait on each other: everything's, or with `-w` that window's,
//! where files are once a wait or a handler is for that, and the cues a
//! wait or a handler is for, in whatever window. A wait hears what
//! happens from the start of the last call before it, in a handler the
//! last in it; with none, from its own start, or in a handler from its
//! event; or from a mark it's given. Each event once, in order, those a
//! wait passes over gone, for handlers too. A script with no handlers
//! passes over those that come as it runs on.
//!
//! It keeps when the script ends too, as `--for` says: a wait waits till
//! then at most, and once it's up the script ends where it is.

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

/// Something come to a script.
pub enum Came {
    /// What Plays said on the events' connection, or why it says no more.
    Said(Result<Said, Failure>),
    /// What a program did.
    Ran(Ran),
    /// Ctrl-C, caught (`stopping`): what waits stops waiting.
    Interrupted,
    /// The clock passed what a wait waits for (`Clock::alarm`).
    Woken,
}

/// What comes next as a script listens.
pub enum Next {
    /// An event: its type and payload.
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

/// What's come to a script, and what's to come.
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
    /// For a script hearing `heard`'s events from the Plays answering at
    /// `socket`, its waits going by `clock`: nothing come yet.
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

    /// The time now, by its clock.
    pub fn now(&self) -> Instant {
        self.clock.now()
    }

    /// When `wait` from now is up, by its clock.
    pub fn after(&self, wait: std::time::Duration) -> Instant {
        self.clock.after(wait)
    }

    /// The script ends at `ends`, if given, as `--for` says.
    pub fn end_at(&mut self, ends: Option<Instant>) {
        self.ends = ends;
    }

    /// When the script ends, as `--for` says, if it does.
    pub fn ends(&self) -> Option<Instant> {
        self.ends
    }

    /// Fine, unless `--for` is up: then the script ends where it is, an
    /// error raised again at each step on, so no `pcall` holds it.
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

    /// Whether `--for` ended the script.
    pub fn over(&self) -> bool {
        self.over
    }

    /// As the function run on stopping begins: it waits as it says,
    /// though `--for` is up.
    pub fn calm(&mut self) {
        self.ends = None;
    }

    /// `by`, or the script's end, if sooner.
    fn by(&self, by: Option<Instant>) -> Option<Instant> {
        [by, self.ends].into_iter().flatten().min()
    }

    /// What a program's threads tell what it does with.
    pub fn sender(&self) -> Sender<Came> {
        self.sender.clone()
    }

    /// As a call begins: a wait after it hears what happens from now on,
    /// and nothing told before. Failing, the call goes on: a wait after
    /// says why.
    pub fn hear_from_now(&mut self) {
        match self.mark() {
            Ok(now) => self.call_began = now,
            Err(failure) => log::debug!("can't hear events: {failure}"),
        }
    }

    /// The place of the first event told from now on, once all told
    /// before has come: a wait given it hears from then.
    pub fn mark(&mut self) -> Result<u64, Failure> {
        self.connect()?;
        let id = self.connection()?.hello()?;
        self.answer(&id)?;
        Ok(self.taken + self.events.len() as u64)
    }

    /// Hear where files are as they play too, from now on.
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

    /// Hear the cue `name` from now on: its block reaching a time or a
    /// frame, once. The block's id.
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

    /// The next event heard, for a wait, by its type, with its payload,
    /// waiting for it until `by`, if given, or the script's end: none by
    /// then.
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

    /// Whether Plays has gone, or is going, as the events say.
    pub fn plays_gone(&self) -> bool {
        self.closed || self.quitting
    }

    /// Pass over those told before `mark`, or else before the last call
    /// began, heard already.
    pub fn pass_over_told(&mut self, mark: Option<u64>) {
        let from = mark.unwrap_or(self.call_began);
        while self.taken < from && self.events.pop_front().is_some() {
            self.taken += 1;
        }
    }

    /// The next thing a program did, waiting for it until `by`, if given,
    /// or the script's end: none by then. Events come meanwhile are kept.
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

    /// The next thing come as the script listens, waiting for it until
    /// `by`, if given: none by then. Events are for `handlers`, if any:
    /// with none, those come are passed over. A wait in a handler hears
    /// from its event on.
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

    /// Wait until `until`, or the script's end if sooner, what comes
    /// meanwhile kept; less once Ctrl-C is caught.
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
