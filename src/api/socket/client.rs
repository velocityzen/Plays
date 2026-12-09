//! The other end of the socket: what the command line, and a Plays handing
//! over the files it was started with, reach the one running with. It
//! asks, waits for each answer, and keeps the events that come meanwhile
//! for `next_event`; or, `Reading`, reads all Plays says on a thread of its
//! own.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::protocol::{Ask, Heard, Incoming, Refusal, Request};
use crate::api::{self, Target};
use crate::files;

/// How long an answer may take: a command runs as a key's does, at once,
/// but the app may be busy.
pub const ANSWER_WAIT: Duration = Duration::from_secs(30);

/// How long to wait for Plays to have said why it shut a client out, as
/// asking failed: it says so as it does.
const SHUT_OUT_WAIT: Duration = Duration::from_millis(500);

/// How long a Plays started may take to answer on its socket.
const START_WAIT: Duration = Duration::from_secs(10);

/// How often to look whether it does.
const START_POLL: Duration = Duration::from_millis(50);

/// Why a request didn't do what it asked.
#[derive(Debug)]
pub enum Failure {
    /// No Plays answers.
    Unreachable(io::Error),
    /// Plays closed the connection: it quit, say, before answering, or
    /// while listened to.
    Closed,
    /// The command didn't run, or couldn't do it.
    Command(api::Error),
    /// Plays couldn't read the request, or this its answer.
    BadRequest(String),
    /// No answer came in time: Plays was asked, and may still do it.
    TimedOut,
}

impl Failure {
    /// The exit status the command line gives it, as Rex's does: those of
    /// `api::Error`, 1 for what Plays couldn't read, 4 for no Plays, or
    /// none any more, 6 for no answer in time.
    pub fn exit_status(&self) -> u8 {
        match self {
            Self::Unreachable(_) | Self::Closed => 4,
            Self::Command(err) => err.exit_status(),
            Self::BadRequest(_) => 1,
            Self::TimedOut => 6,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(err) => write!(f, "can't reach Plays: {err}"),
            Self::Closed => f.write_str("Plays closed the connection"),
            Self::Command(err) => err.fmt(f),
            Self::BadRequest(why) => write!(f, "Plays didn't understand: {why}"),
            Self::TimedOut => {
                f.write_str("Plays didn't answer in time: it may still do what was asked")
            }
        }
    }
}

impl std::error::Error for Failure {}

impl From<io::Error> for Failure {
    fn from(err: io::Error) -> Self {
        Self::Unreachable(err)
    }
}

/// Connected to a Plays.
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    /// The last request's id.
    asked: u64,
    /// Events that came while waiting for an answer, by type, with their
    /// payloads.
    events: VecDeque<(String, Value)>,
    /// What's been read of a line not read whole yet, as waiting for it
    /// ran out.
    partial: Vec<u8>,
    /// How long an answer may take.
    answer_wait: Duration,
}

impl Client {
    /// Connect to the Plays answering at `path`.
    pub fn connect(path: &Path) -> io::Result<Self> {
        let writer = connected(path, super::this_user())?;
        Ok(Self {
            reader: BufReader::new(writer.try_clone()?),
            writer,
            asked: 0,
            events: VecDeque::new(),
            partial: Vec::new(),
            answer_wait: ANSWER_WAIT,
        })
    }

    /// Wait at most `wait` for each answer, not `ANSWER_WAIT`.
    #[cfg(test)]
    pub fn answering_within(&mut self, wait: Duration) {
        self.answer_wait = wait;
    }

    /// Ask, and wait for the answer: one not come in time may still.
    pub fn request(&mut self, ask: Ask) -> Result<Value, Failure> {
        let id = match send(&mut self.writer, &mut self.asked, ask) {
            Ok(id) => id,
            Err(failure) => return Err(self.shut_out().unwrap_or(failure)),
        };
        self.wait(Some(self.answer_wait));
        loop {
            let came = match self.next() {
                Err(Failure::Unreachable(err)) if timed_out(&err) => Err(Failure::TimedOut),
                came => came,
            };
            match came? {
                Incoming::Event { kind, payload } => self.events.push_back((kind, payload)),
                // No seat for this client, as Plays has as many as it
                // takes.
                Incoming::Answer {
                    id: Value::Null,
                    outcome: Err(refusal),
                } => return Err(refused(refusal)),
                Incoming::Answer { id: answered, .. } if answered != id => {
                    log::debug!("an answer to another request: {answered}");
                }
                Incoming::Answer { outcome, .. } => return answered(outcome),
            }
        }
    }

    /// Why Plays shut this client out, as it has as many as it takes, if
    /// it did: said before it closed the connection, so asking failed.
    fn shut_out(&mut self) -> Option<Failure> {
        self.wait(Some(SHUT_OUT_WAIT));
        match self.next() {
            Ok(Incoming::Answer {
                id: Value::Null,
                outcome: Err(refusal),
            }) => Some(refused(refusal)),
            _ => None,
        }
    }

    /// What Plays is: its version, its process id, and this client's
    /// number.
    pub fn hello(&mut self) -> Result<Value, Failure> {
        self.request(Ask::Hello)
    }

    /// Every command, described, by id.
    pub fn commands(&mut self) -> Result<Value, Failure> {
        self.request(Ask::Commands)
    }

    /// The command `command`, described.
    pub fn describe(&mut self, command: &str) -> Result<Value, Failure> {
        self.request(Ask::Describe {
            command: command.to_owned(),
        })
    }

    /// Run `command`, with `args` (null for none), on what `target` names.
    pub fn call(&mut self, command: &str, args: Value, target: Target) -> Result<Value, Failure> {
        self.request(Ask::Call {
            command: command.to_owned(),
            args: full_paths(command, args),
            target,
        })
    }

    /// Hear `heard`'s events from now on, positions too with `positions`.
    pub fn subscribe(&mut self, heard: Heard, positions: bool) -> Result<Value, Failure> {
        self.request(Ask::Subscribe {
            scope: heard,
            positions,
        })
    }

    /// Hear, once subscribed, the cue `name`: its block reaching a time or
    /// a frame. The block's id and its window's.
    pub fn cue(&mut self, name: &str) -> Result<Value, Failure> {
        self.request(Ask::Cue {
            name: name.to_owned(),
        })
    }

    /// The next event heard, by type, with its payload, waiting for it as
    /// long as it takes.
    pub fn next_event(&mut self) -> Result<(String, Value), Failure> {
        loop {
            if let Some(event) = self.next_event_by(None)? {
                return Ok(event);
            }
        }
    }

    /// The next event heard, waiting for it until `by`, if given; none if
    /// none came by then.
    pub fn next_event_by(
        &mut self,
        by: Option<Instant>,
    ) -> Result<Option<(String, Value)>, Failure> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Ok(Some(event));
            }
            let left = by.map(|by| by.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                return Ok(None);
            }
            self.wait(left);
            match self.next() {
                Ok(Incoming::Event { kind, payload }) => return Ok(Some((kind, payload))),
                Ok(Incoming::Answer { id, .. }) => log::debug!("an answer to no request: {id}"),
                Err(Failure::Unreachable(err)) if timed_out(&err) => return Ok(None),
                Err(failure) => return Err(failure),
            }
        }
    }

    /// How many events came while waiting for answers, waiting for
    /// `next_event`.
    #[cfg(test)]
    pub fn events_waiting(&self) -> usize {
        self.events.len()
    }

    /// Its socket, for a test to hand to another process.
    #[cfg(test)]
    pub fn socket(&self) -> &UnixStream {
        &self.writer
    }

    /// Wait at most `wait` for what Plays sends, or with none as long as it
    /// takes.
    fn wait(&self, wait: Option<Duration>) {
        // Refused once Plays has gone, on macOS, though what it sent before
        // is there to read; reading says it's gone.
        self.reader.get_ref().set_read_timeout(wait).ok();
    }

    /// The next line Plays sends, read. What's read of it before waiting
    /// for it runs out is kept for the next try.
    fn next(&mut self) -> Result<Incoming, Failure> {
        self.reader.read_until(b'\n', &mut self.partial)?;
        incoming(&std::mem::take(&mut self.partial))
    }
}

impl Drop for Client {
    /// Closed both ways, not only here, so Plays hears it leave: on macOS a
    /// process started as it connected may have its socket too, and would
    /// keep it open.
    fn drop(&mut self) {
        self.writer.shutdown(Shutdown::Both).ok();
    }
}

/// What Plays says on a connection read on a thread of its own.
#[derive(Debug)]
pub enum Said {
    /// An event: its type and payload.
    Event(String, Value),
    /// The answer to the request with this id: what it comes to.
    Answer(Value, Result<Value, Failure>),
}

/// A connection to a Plays read on a thread of its own, for a client
/// waiting on other things too: what Plays says goes to `heard` as it
/// comes, answers to its requests too, until the connection closes or
/// `heard` wants no more. An error answering no request is why it does,
/// as Plays has as many clients as it takes.
pub struct Reading {
    writer: UnixStream,
    /// The last request's id.
    asked: u64,
}

impl Reading {
    /// Connect to the Plays answering at `path`.
    pub fn connect(
        path: &Path,
        mut heard: impl FnMut(Result<Said, Failure>) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let writer = connected(path, super::this_user())?;
        let mut reader = BufReader::new(writer.try_clone()?);
        thread::spawn(move || {
            loop {
                let mut line = Vec::new();
                let said = match reader.read_until(b'\n', &mut line) {
                    Ok(_) => incoming(&line).and_then(|incoming| match incoming {
                        Incoming::Event { kind, payload } => Ok(Said::Event(kind, payload)),
                        Incoming::Answer {
                            id: Value::Null,
                            outcome: Err(refusal),
                        } => Err(refused(refusal)),
                        Incoming::Answer { id, outcome } => Ok(Said::Answer(id, answered(outcome))),
                    }),
                    Err(err) => Err(err.into()),
                };
                let over = matches!(said, Err(Failure::Closed | Failure::Unreachable(_)));
                if !heard(said) || over {
                    return;
                }
            }
        });
        Ok(Self { writer, asked: 0 })
    }

    /// Ask what Plays is: the id its answer comes with, after every event
    /// told before.
    pub fn hello(&mut self) -> Result<Value, Failure> {
        send(&mut self.writer, &mut self.asked, Ask::Hello)
    }

    /// Hear `heard`'s events from now on, positions too with `positions`:
    /// the id its answer comes with.
    pub fn subscribe(&mut self, heard: Heard, positions: bool) -> Result<Value, Failure> {
        let ask = Ask::Subscribe {
            scope: heard,
            positions,
        };
        send(&mut self.writer, &mut self.asked, ask)
    }

    /// Hear the cue `name`, as `Client::cue` does: the id its answer comes
    /// with.
    pub fn cue(&mut self, name: &str) -> Result<Value, Failure> {
        let ask = Ask::Cue {
            name: name.to_owned(),
        };
        send(&mut self.writer, &mut self.asked, ask)
    }
}

impl Drop for Reading {
    /// Closed both ways, so the thread reading it ends.
    fn drop(&mut self) {
        self.writer.shutdown(Shutdown::Both).ok();
    }
}

/// Send `ask` on `writer`, the request after `asked`: its id.
fn send(writer: &mut UnixStream, asked: &mut u64, ask: Ask) -> Result<Value, Failure> {
    *asked += 1;
    let id = Value::from(*asked);
    let request = Request {
        id: id.clone(),
        ask,
    };
    let line =
        serde_json::to_string(&request).map_err(|err| Failure::BadRequest(err.to_string()))?;
    writeln!(writer, "{line}")?;
    Ok(id)
}

/// What a request comes to, answered with `outcome`.
fn answered(outcome: Result<Value, Refusal>) -> Result<Value, Failure> {
    outcome.map_err(refused)
}

/// Why Plays didn't do what it was asked, as `refusal` says.
fn refused(refusal: Refusal) -> Failure {
    match refusal {
        Refusal::Command(err) => Failure::Command(err),
        Refusal::BadRequest(why) => Failure::BadRequest(why),
    }
}

/// `line`, read whole, as Plays sent it: none, if it closed the connection
/// before ending it.
fn incoming(line: &[u8]) -> Result<Incoming, Failure> {
    if line.last() != Some(&b'\n') {
        return Err(Failure::Closed);
    }
    Incoming::read(&String::from_utf8_lossy(line)).map_err(Failure::BadRequest)
}

/// Whether `err` says waiting for Plays ran out.
fn timed_out(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// Connected to the Plays answering at `path`, if it runs as `user`: one
/// of another user's, answering through a folder they could change, isn't
/// told what this one asks, as Plays shuts out another's clients.
pub(super) fn connected(path: &Path, user: libc::uid_t) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path)?;
    if super::os::peer(&stream)? != user {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("another user's Plays answers at {}", path.display()),
        ));
    }
    Ok(stream)
}

/// Hand `args`, the files, folders and URLs a Plays was started with, to
/// the one answering at `path`, which opens them and comes to the front;
/// with none, it comes to the front.
pub fn hand_over(path: &Path, args: &[OsString]) -> Result<(), Failure> {
    let urls = args.iter().map(|arg| address(arg)).collect();
    Client::connect(path)?.request(Ask::HandOver { urls })?;
    Ok(())
}

/// What opens `arg` in a Plays that may have started elsewhere: a URL as
/// given, which it opens or says why it can't, or a file by its full path,
/// from here or from `~`, whole, as `files::address` has it.
pub fn address(arg: &OsStr) -> String {
    if let Some(text) = arg.to_str()
        && text.contains("://")
    {
        return text.to_owned();
    }
    files::address(&files::full(Path::new(arg)))
}

/// `args` for the command `command`, each of its paths as `address` has
/// it: Plays runs elsewhere, and takes them in full.
fn full_paths(command: &str, mut args: Value) -> Value {
    let (Some(spec), Some(given)) = (api::find(command), args.as_object_mut()) else {
        return args;
    };
    for arg in spec.args.iter().filter(|arg| arg.path) {
        let texts = match given.get_mut(arg.name) {
            Some(Value::Array(items)) => items.iter_mut().collect(),
            Some(text) => vec![text],
            None => Vec::new(),
        };
        for text in texts {
            if let Value::String(path) = text {
                *path = address(OsStr::new(path.as_str()));
            }
        }
    }
    args
}

/// Connect to the Plays answering at `path`; with none answering, start
/// one with `start`, if given, and wait for it to answer, for at most
/// `START_WAIT`.
pub fn connect_or_start(
    path: &Path,
    start: Option<&dyn Fn() -> io::Result<()>>,
) -> Result<Client, Failure> {
    let err = match Client::connect(path) {
        Ok(client) => return Ok(client),
        Err(err) => err,
    };
    let Some(start) = start.filter(|_| none_answers(&err)) else {
        return Err(err.into());
    };
    start()?;
    let started = Instant::now();
    loop {
        thread::sleep(START_POLL);
        match Client::connect(path) {
            Ok(client) => return Ok(client),
            Err(err) if started.elapsed() >= START_WAIT => return Err(err.into()),
            Err(_) => {}
        }
    }
}

/// Whether `err`, connecting, says no Plays answers there: there's no
/// socket, or one left by a Plays that's gone.
pub fn none_answers(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

/// Start Plays, this program, apart from this process: it outlives it,
/// out of the terminal's way, its output going nowhere. By its own path,
/// not the link a terminal ran it by; on macOS, as the app it's in, if it's
/// in one (`opening`). Not in tests, which would start themselves.
pub fn start_plays() -> io::Result<()> {
    let program = std::env::current_exe()?.canonicalize()?;
    let socket = std::env::var_os(super::VARIABLE).filter(|socket| !socket.is_empty());
    if let Some(mut open) = opening(&program, socket.as_deref()) {
        match quietly(&mut open).status() {
            Ok(opened) if opened.success() => return Ok(()),
            Ok(opened) => log::debug!("open couldn't start Plays: {opened}"),
            Err(err) => log::debug!("can't run open: {err}"),
        }
    }
    quietly(&mut Command::new(program))
        .process_group(0)
        .spawn()
        .map(drop)
}

/// `command`, reading nothing and its output going nowhere.
fn quietly(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

/// On macOS, what opens the app `program` is in, if it's in one, as the
/// Finder does, so what the system lets it do (the local network, folders
/// it asks for) is asked for and kept as Plays', not the terminal's it was
/// started from: a new one, as the one running may answer on another
/// socket, kept in the background, with `socket` named if it's given.
pub fn opening(program: &Path, socket: Option<&OsStr>) -> Option<Command> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let macos = program.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let in_app = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension()? == "app";
    if !in_app {
        return None;
    }
    let mut open = Command::new("open");
    open.args(["-n", "-g", "-a"]).arg(app);
    if let Some(socket) = socket {
        let mut named = OsString::from(format!("{}=", super::VARIABLE));
        named.push(socket);
        open.arg("--env").arg(named);
    }
    Some(open)
}

#[cfg(test)]
#[path = "tests/client.rs"]
mod tests;
