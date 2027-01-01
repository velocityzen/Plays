//! The receiver, which is the side that plays the media.
//!
//! Each connection has its own thread. An unknown sender can only ask to pair.
//! The receiver then creates a PIN, the application shows it, and the sender
//! has one attempt. The application holds the state of the pairing ([`Core`]). A paired sender proves its identity and says its name.
//! After that, each of its requests goes to the application as an [`Asked`]
//! value, which the application answers.
//!
//! The application reports events with [`Tells`]. Another thread writes the
//! messages, in order, so the application never waits for a slow sender. A
//! connection with too many unsent messages is closed.

use std::fmt;
use std::io::{self, Write as _};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use network::clock::Clock;
use network::events::{Events, Receiver as Heard};
use network::http::Deadline;
use network::listening::{Connections, Limits, Listening, Taken};
use pairing::channel::{Keys, Sealed};
use pairing::{Controller, Identity, Outcome, Verifying};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::message::{Command, Event, MAX_NAME, Opening, Said, Status, shown};
use crate::setup::Keeper;
use crate::wire::{self, Kind, Lines, line, read_frame, write_frame};

/// The most connections at once, and the most from one address: more are
/// let go of as they come.
const LIMITS: Limits = Limits {
    all: 16,
    from_one: 8,
};
/// How long a connection has till its sender is verified, or is shown a
/// PIN; how long it has the PIN for, as it's typed; and again as long as at
/// first once that's tried.
const UNVERIFIED: Duration = Duration::from_secs(30);
const TYPING: Duration = Duration::from_secs(300);
/// How long a verified sender may say nothing: it asks where the cast is
/// far more often.
const IDLE: Duration = Duration::from_secs(300);
/// How long the other side has to take what's written.
const WRITE: Duration = Duration::from_secs(5);
/// How many lines may wait to be written before the connection ends.
const OUTBOX: usize = 64;
/// How long the app has to answer a request.
pub(crate) const ANSWER: Duration = Duration::from_secs(10);

/// The senders that a receiver is paired with, which the application stores.
///
/// The receiver calls these methods on the threads of its connections.
pub trait Senders: Send + Sync {
    /// Returns the public key of the sender `id`, or `None` if it is not
    /// paired.
    fn key(&self, id: &str) -> Option<[u8; 32]>;

    /// Stores a sender that just paired, in place of an earlier pairing with
    /// the same id. `name` is the name that it gave, if any.
    fn keep(&self, sender: &Controller, name: Option<&str>);

    /// Removes the sender `id`. Returns `false` if it was not paired.
    fn forget(&self, id: &str) -> bool;
}

/// Something that a receiver reports to the application.
pub enum Incoming {
    /// A sender asks to pair. Show `pin` until [`PinDone`](Self::PinDone).
    ///
    /// The name in `from` is what the sender calls itself. Nothing proves that
    /// it is true.
    Pin { pin: String, from: Option<String> },
    /// The PIN is not valid anymore, so hide it. It was used, or the sender is
    /// gone.
    PinDone,
    /// A sender is now paired, and [`Senders`] has it.
    Paired {
        /// The id and the public key of the sender.
        sender: Controller,
        /// The name of the sender, if it gave one.
        name: Option<String>,
    },
    /// A paired sender connected.
    Connected(Connection),
    /// The paired sender with the id `sender` asked to be removed, and
    /// [`Senders`] does not have it anymore.
    Forgot { sender: String },
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pin { from, .. } => f.debug_struct("Pin").field("from", from).finish(),
            Self::PinDone => f.write_str("PinDone"),
            Self::Paired { sender, name } => f
                .debug_struct("Paired")
                .field("sender", &sender.id)
                .field("name", name)
                .finish(),
            Self::Connected(connection) => f.debug_tuple("Connected").field(connection).finish(),
            Self::Forgot { sender } => f.debug_struct("Forgot").field("sender", sender).finish(),
        }
    }
}

/// A connection from a paired sender.
pub struct Connection {
    /// The id of the sender. You can pass it to [`Receiver::forget`].
    pub sender: String,
    /// The name of the sender, as text for the user.
    pub name: String,
    /// The version of Plays on the sender.
    pub version: String,
    /// The requests of the sender. The channel ends when the connection ends.
    pub commands: Heard<Asked>,
    /// Reports events to the sender.
    pub tells: Tells,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("sender", &self.sender)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What's said to a sender, written on a thread of its own in the order
/// it's said.
#[derive(Clone)]
struct Writer {
    lines: SyncSender<Line>,
    stream: Arc<TcpStream>,
}

/// What the thread that writes does next.
enum Line {
    Write(Vec<u8>),
    /// End the connection, as the last was written.
    End,
}

impl Writer {
    /// Write to `stream`, sealed with `keys`, till told to end, or till it
    /// can't.
    fn start(stream: &TcpStream, keys: Keys) -> io::Result<(Self, JoinHandle<()>)> {
        let mut sealed = Sealed::new(stream.try_clone()?, keys);
        let (lines, waiting) = mpsc::sync_channel(OUTBOX);
        let writing = thread::Builder::new()
            .name("plays receiver writer".into())
            .spawn(move || {
                while let Ok(Line::Write(line)) = waiting.recv() {
                    if let Err(err) = sealed.write_all(&line) {
                        log::info!("a sender can't be told more: {err}");
                        break;
                    }
                }
                let _ = sealed.get_ref().shutdown(Shutdown::Both);
            })?;
        let stream = Arc::new(stream.try_clone()?);
        Ok((Self { lines, stream }, writing))
    }

    /// Have `said` written, without waiting: whether it's to be. With no
    /// room for it, the connection ends.
    fn say(&self, said: &Said) -> bool {
        match line(said) {
            Ok(line) => self.put(Line::Write(line)),
            Err(err) => {
                log::warn!("can't tell a sender {said:?}: {err}");
                false
            }
        }
    }

    /// End the connection once what was said is written; without waiting.
    fn end(&self) {
        self.put(Line::End);
    }

    fn put(&self, line: Line) -> bool {
        match self.lines.try_send(line) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                log::warn!("a sender doesn't read what it's told: letting go of it");
                let _ = self.stream.shutdown(Shutdown::Both);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// As `say`, waiting for room: on the connection's own thread, which
    /// reads no more till then.
    fn say_in_turn(&self, said: &Said) -> Result<()> {
        let line = Line::Write(line(said)?);
        self.lines.send(line).map_err(|_| Error::Ended)
    }
}

/// Reports events to one sender.
#[derive(Clone)]
pub struct Tells(Writer);

impl Tells {
    /// Sends `event` to the sender, without a wait.
    ///
    /// Returns `false` if the connection is known to be over. The events
    /// [`Event::Gone`] and [`Event::Forgotten`] are never sent this way. The
    /// sender creates the first one itself, and [`Receiver::forget`] sends the
    /// second one.
    pub fn tell(&self, event: &Event) -> bool {
        let said = match event {
            Event::Ended => Said::Ended,
            Event::Stopped => Said::Stopped,
            Event::Replaced => Said::Replaced,
            Event::Failed(why) => Said::Failed { why: why.clone() },
            Event::Gone | Event::Forgotten => return false,
        };
        self.0.say(&said)
    }
}

/// A request that the application must answer.
///
/// If you drop this value without an answer, the request is refused. The
/// answer is sent in the background. Events that you report after the answer
/// also arrive after it.
pub struct Asked {
    /// The request, which passed [`Command::checked`].
    pub command: Command,
    answer: Answer,
}

impl Asked {
    /// Answers that the request is done.
    pub fn done(self) {
        let re = self.answer.re;
        self.answer.give(&Said::Done { re });
    }

    /// Answers with the current `status`.
    pub fn status(self, status: Status) {
        let re = self.answer.re;
        self.answer.give(&Said::Status {
            re,
            status: sendable(status),
        });
    }

    /// Refuses the request, for the reason `why`.
    pub fn refuse(self, why: impl Into<String>) {
        let re = self.answer.re;
        self.answer.give(&Said::Refused {
            re,
            why: why.into(),
        });
    }
}

/// `status` as it's sent: a position that isn't a finite number as 0,
/// such a duration as none, and such a speed as its own, as JSON has no
/// such numbers and the sender would hear none of it.
fn sendable(status: Status) -> Status {
    Status {
        position: Some(status.position)
            .filter(|position| position.is_finite())
            .unwrap_or_default(),
        duration: status.duration.filter(|duration| duration.is_finite()),
        speed: Some(status.speed)
            .filter(|speed| speed.is_finite())
            .unwrap_or(1.0),
        ..status
    }
}

/// Where the answer to a request goes: the sender, by the request's
/// number.
struct Answer {
    re: u64,
    writer: Writer,
    /// Set once, by whoever answers it: the app, or the connection, which
    /// refuses it as the app didn't answer in time. Only who set it writes,
    /// so the app doesn't wait while the connection does.
    answered: Arc<OnceLock<()>>,
    /// Tells the connection it was answered, and whether that's written.
    written: mpsc::Sender<bool>,
}

impl Answer {
    /// Have `said` written to the sender, where it wasn't answered.
    fn give(self, said: &Said) {
        if self.answered.set(()).is_ok() {
            let _ = self.written.send(self.writer.say(said));
        }
    }
}

impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Asked")
            .field("command", &self.command)
            .finish_non_exhaustive()
    }
}

/// The sender verified on a connection, and what tells it what happens,
/// once it said who it is.
type Verified = Option<(String, Writer)>;

struct Shared {
    identity: Identity,
    senders: Arc<dyn Senders>,
    connections: Arc<Connections<Verified>>,
    incoming: Events<Incoming>,
    /// How long the app has to answer a request: `ANSWER`, but in tests.
    answer_within: Duration,
    clock: Clock,
}

/// Accepts connections from senders until it is dropped.
pub struct Receiver {
    shared: Arc<Shared>,
    listening: Listening<Verified>,
}

impl Receiver {
    /// Starts to accept connections at the address `at`.
    ///
    /// Create the `identity` with [`identity`](crate::identity). The receiver
    /// accepts the `senders`, and stores there who pairs with it. It reaches the
    /// state of the pairing with `keeper`. The returned channel reports what
    /// happens.
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    pub fn start<K: Keeper>(
        identity: Identity,
        senders: Arc<dyn Senders>,
        keeper: Arc<K>,
        at: SocketAddr,
    ) -> Result<(Self, Heard<Incoming>)> {
        Self::start_timed(identity, senders, keeper, at, ANSWER, Clock::system())
    }

    /// As `start`, giving the app `answer_within` to answer each request,
    /// and timing the senders by `clock`.
    pub(crate) fn start_timed<K: Keeper>(
        identity: Identity,
        senders: Arc<dyn Senders>,
        keeper: Arc<K>,
        at: SocketAddr,
        answer_within: Duration,
        clock: Clock,
    ) -> Result<(Self, Heard<Incoming>)> {
        let (incoming, heard) = network::events::events();
        let shared = Arc::new(Shared {
            identity,
            senders,
            connections: Connections::new(LIMITS),
            incoming,
            answer_within,
            clock,
        });
        let serving = Arc::clone(&shared);
        let listening = Listening::start(
            at,
            "plays receiver",
            (Arc::clone(&shared.connections), shared.clock.clone()),
            |_| true,
            move |taken| {
                if let Err(err) = converse(&serving, &*keeper, &taken) {
                    log::info!("the connection of a sender at {} ended: {err}", taken.from);
                }
                serving.release(&*keeper, taken.number());
            },
        )?;
        Ok((Self { shared, listening }, heard))
    }

    /// Returns the id of the receiver.
    pub fn id(&self) -> &str {
        self.shared.identity.id()
    }

    /// Returns the port of the receiver.
    pub fn port(&self) -> u16 {
        self.listening.address().port()
    }

    /// Removes the pairing with the sender `id`, also from its [`Senders`],
    /// and closes its connections.
    ///
    /// A connected sender gets [`Event::Forgotten`]. All other senders get
    /// [`pairing::Error::Forgotten`] when they connect again. Returns `false`
    /// if there was no such pairing.
    pub fn forget(&self, id: &str) -> bool {
        self.shared.forget(id)
    }

    /// Closes the connection with this `number`, such as the one that
    /// [`Core::refuse`](crate::Core::refuse) returns. Does nothing if it ended
    /// already.
    pub fn close(&self, number: u64) {
        if let Some(open) = self.shared.connections.open().get(&number) {
            open.close();
        }
    }
}

/// Pairing, in plain frames, till pair-verify gives a secret, then what
/// the sender asks. The connection was `taken` then, and is let go of if its
/// sender isn't verified in time, however much it says.
fn converse(shared: &Shared, keeper: &impl Keeper, taken: &Taken<Verified>) -> Result<()> {
    let (stream, number) = (&*taken.stream, taken.number());
    let mut plain = Deadline::with_clock(stream, shared.clock.clone());
    plain.start_from(taken.at, UNVERIFIED);
    let mut typing = false;
    let mut verifying = Verifying::default();
    while let Some((kind, message)) = read_frame(&mut plain)? {
        match kind {
            Kind::Setup => {
                let reply = shared.setup(keeper, taken, &message)?;
                write_frame(&mut plain, Kind::Setup, &reply)?;
                let typed = typing;
                typing = keeper.with(|core| core.is_pairing(number));
                if typing != typed {
                    plain.start(if typing { TYPING } else { UNVERIFIED });
                }
            }
            Kind::Verify => {
                let key = |sender: &str| shared.senders.key(sender);
                let (reply, outcome) = (shared.identity).verify(&mut verifying, &message, key)?;
                write_frame(&mut plain, Kind::Verify, &reply)?;
                if let Outcome::Secret {
                    secret,
                    controller: Some(sender),
                } = outcome
                {
                    return sealed(shared, stream, number, &secret, sender);
                }
            }
        }
    }
    Ok(())
}

impl Shared {
    /// The answer to pair-setup `message` on the connection `taken`. What
    /// happened is told while the core is held, so in the order it did; but
    /// who paired is kept once it isn't, and before it hears so, as it may
    /// connect at once.
    fn setup(
        &self,
        keeper: &impl Keeper,
        taken: &Taken<Verified>,
        message: &[u8],
    ) -> Result<Vec<u8>> {
        let (reply, paired) = keeper.with(|core| {
            let asker = (taken.number(), taken.from);
            let (reply, happened) = core.setup(&self.identity, asker, message, self.clock.now())?;
            let paired = match happened {
                Some(Incoming::Paired { sender, name }) => Some((sender, name)),
                happened => {
                    self.tell(happened);
                    None
                }
            };
            Ok::<_, Error>((reply, paired))
        })?;
        if let Some((sender, name)) = paired {
            self.senders.keep(&sender, name.as_deref());
            self.tell(Some(Incoming::Paired { sender, name }));
        }
        Ok(reply)
    }

    /// Connection `number` ended: a PIN it had is shown no more.
    fn release(&self, keeper: &impl Keeper, number: u64) {
        keeper.with(|core| self.tell(core.release(number, self.clock.now())));
    }

    /// Have the app hear what `happened`, if anything did.
    fn tell(&self, happened: Option<Incoming>) {
        if let Some(happened) = happened {
            self.incoming.send(happened);
        }
    }

    /// Take the sender paired as `id` no more, and end its connections,
    /// telling it so on each: whether it was paired.
    fn forget(&self, id: &str) -> bool {
        let forgot = self.senders.forget(id);
        for open in self.connections.open().values() {
            if let Some((_, writer)) = open.of.as_ref().filter(|(sender, _)| sender == id) {
                // Gone already, it hears nothing.
                writer.say(&Said::Forgot);
                writer.end();
            }
        }
        forgot
    }
}

/// A verified sender's connection, sealed with keys from `secret`: who it
/// is, then each request, answered, till it ends.
fn sealed(
    shared: &Shared,
    stream: &TcpStream,
    number: u64,
    secret: &[u8],
    sender: String,
) -> Result<()> {
    let keys = wire::keys(secret).swapped();
    stream.set_read_timeout(Some(IDLE))?;
    stream.set_write_timeout(Some(WRITE))?;
    let lines = Lines::new(Sealed::new(stream.try_clone()?, keys));
    let (writer, writing) = Writer::start(stream, keys)?;
    let ended = hear(shared, lines, number, &writer, sender);
    // What was said last is written before the connection is closed.
    let _ = writer.lines.send(Line::End);
    let _ = writing.join();
    ended
}

/// What a verified `sender` asks over `lines`, as `sealed` says, answered
/// with `writer`.
fn hear(
    shared: &Shared,
    mut lines: Lines<Sealed<TcpStream>>,
    number: u64,
    writer: &Writer,
    sender: String,
) -> Result<()> {
    let Some(line) = lines.next()? else {
        return Ok(());
    };
    let (id, opening) = request(&line)?;
    let opening =
        opening.map_err(|why| Error::protocol(format!("a sender's first words: {why}")))?;
    let (name, version) = match opening {
        Opening::Hello { name, version } => (name, version),
        // As pair-verify proved it's that sender, it alone asks. Its
        // other connections end, as it forgot this one.
        Opening::Forget => {
            if shared.forget(&sender) {
                shared.incoming.send(Incoming::Forgot { sender });
            }
            return writer.say_in_turn(&Said::Done { re: id });
        }
    };
    // Forgotten as it verified, it's let go of here.
    if let Some(open) = shared.connections.open().get_mut(&number) {
        open.of = Some((sender.clone(), writer.clone()));
    }
    if shared.senders.key(&sender).is_none() {
        return Ok(());
    }
    writer.say_in_turn(&Said::Done { re: id })?;
    let (asks, commands) = network::events::events();
    shared.incoming.send(Incoming::Connected(Connection {
        sender,
        name: shown(&name, MAX_NAME),
        version: shown(&version, MAX_NAME),
        commands,
        tells: Tells(writer.clone()),
    }));
    while let Some(line) = lines.next()? {
        let (id, command) = request::<Command>(&line)?;
        let stop = matches!(command, Ok(Command::Stop));
        match command.and_then(Command::checked) {
            Err(why) => writer.say_in_turn(&Said::Refused { re: id, why })?,
            Ok(command) => {
                answer(&asks, command, id, writer, shared.answer_within)?;
            }
        }
        if stop {
            break;
        }
    }
    Ok(())
}

/// A request's number, and what it asks, or why it can't be read. A line
/// that isn't JSON, or isn't numbered, is an error.
pub(crate) fn request<C: for<'de> Deserialize<'de>>(
    line: &[u8],
) -> Result<(u64, std::result::Result<C, String>)> {
    let value: Value =
        serde_json::from_slice(line).map_err(|err| Error::protocol(err.to_string()))?;
    let id = value
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| Error::protocol("a request with no number"))?;
    let command = C::deserialize(&value).map_err(|err| format!("it isn't known here: {err}"));
    Ok((id, command))
}

/// Have the app answer `command`, as numbered `id`, which it writes with
/// `writer` as it does: refused where the app doesn't take it, or doesn't
/// answer within `limit`. An error where the answer couldn't be written.
fn answer(
    asks: &Events<Asked>,
    command: Command,
    id: u64,
    writer: &Writer,
    limit: Duration,
) -> Result<()> {
    let answered = Arc::new(OnceLock::new());
    let (written, heard) = mpsc::channel();
    let asked = Asked {
        command,
        answer: Answer {
            re: id,
            writer: writer.clone(),
            answered: Arc::clone(&answered),
            written,
        },
    };
    let why = match asks.send(asked) {
        false => "it isn't playing what's cast",
        true => match heard.recv_timeout(limit) {
            Ok(written) => return wrote(written),
            Err(_) => "it didn't answer",
        },
    };
    if answered.set(()).is_err() {
        // The app answered as its time ran out.
        return wrote(heard.recv().unwrap_or(false));
    }
    let said = Said::Refused {
        re: id,
        why: why.into(),
    };
    writer.say_in_turn(&said)
}

/// Whether an answer was `written`, as an error where it wasn't: the
/// connection is over.
fn wrote(written: bool) -> Result<()> {
    match written {
        true => Ok(()),
        false => Err(Error::Ended),
    }
}

#[cfg(test)]
#[path = "tests/receiver_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/receiver_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/receiver.rs"]
pub(crate) mod tests;
