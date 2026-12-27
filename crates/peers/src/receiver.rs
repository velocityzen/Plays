//! The receiver, which is the side that plays the media.
//!
//! Each connection has its own thread. An unknown sender can only ask to pair.
//! The receiver then creates a PIN, the application shows it, and the sender
//! has one attempt. A paired sender proves its identity and says its name.
//! After that, each of its requests goes to the application as an [`Asked`]
//! value, which the application answers.
//!
//! The application reports events with [`Tells`]. Another thread writes the
//! messages, in order, so the application never waits for a slow sender. A
//! connection with too many unsent messages is closed.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Write as _};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::events::{Events, Receiver as Heard};
use network::http::Deadline;
use network::listening::{Connections, Limits, Listening, Taken};
use network::lock;
use pairing::channel::{Keys, Sealed};
use pairing::tlv8::{Tag, Tlv};
use pairing::{Accessory, Controller, Identity, Outcome, Verifying};
use serde::Deserialize;
use serde_json::Value;

use crate::browser::{disown, own};
use crate::error::{Error, Result};
use crate::message::{Command, Event, MAX_NAME, Opening, Said, Status, shown};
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
const ANSWER: Duration = Duration::from_secs(10);

/// The number of wrong PINs in a row after which the receiver accepts no more
/// pairings. The count starts again with a new [`Receiver`].
///
/// A PIN has 4 digits, so someone who guesses succeeds with a probability of
/// at most 1 in 1,000.
pub const MAX_WRONG_PINS: u32 = 10;

/// How many PINs an address may ask for and leave, before it waits for the
/// next: as someone who closes the wrong window does.
const LEFT_FREE: u32 = 2;
/// How long it waits then, and everyone after the user cancels a pairing:
/// twice as long after each one more, up to `MAX_WAIT`.
const AFTER_LEFT: Duration = Duration::from_secs(10);
const AFTER_CANCEL: Duration = Duration::from_secs(30);
const MAX_WAIT: Duration = Duration::from_secs(3600);

/// The error codes of pairing messages refusing.
const AUTHENTICATION: u8 = 2;
const BACKOFF: u8 = 3;
const MAX_TRIES: u8 = 5;
const BUSY: u8 = 7;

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
    /// A sender is now paired. Store it, and pass it to the next
    /// [`Receiver::start`].
    Paired {
        /// The id and the public key of the sender.
        sender: Controller,
        /// The name of the sender, if it gave one.
        name: Option<String>,
    },
    /// A paired sender connected.
    Connected(Connection),
    /// The paired sender with the id `sender` asked to be removed. Delete what
    /// you stored about it.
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
    /// Whether it was answered: by the app, or as refused, as the app didn't
    /// answer in time.
    answered: Arc<Mutex<bool>>,
    /// Tells the connection it was answered, and whether that's written.
    written: mpsc::Sender<bool>,
}

impl Answer {
    /// Have `said` written to the sender, where it wasn't answered.
    fn give(self, said: &Said) {
        let mut answered = lock(&self.answered);
        if *answered {
            return;
        }
        *answered = true;
        let written = self.writer.say(said);
        drop(answered);
        let _ = self.written.send(written);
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
    accessory: Mutex<Accessory>,
    pairing: Mutex<Pairing>,
    connections: Arc<Connections<Verified>>,
    incoming: Events<Incoming>,
    /// How long the app has to answer a request: `ANSWER`, but in tests.
    answer_within: Mutex<Duration>,
    clock: Clock,
}

/// Accepts connections from senders until it is dropped.
pub struct Receiver {
    shared: Arc<Shared>,
    listening: Listening<Verified>,
    // Dropped after `listening`, once it takes no one.
    id: Own,
}

/// The id of this computer's own receiver, no device to cast to meanwhile.
struct Own(String);

impl Drop for Own {
    fn drop(&mut self) {
        disown(&self.0);
    }
}

impl Receiver {
    /// Starts to accept connections at the address `at`.
    ///
    /// Create the `identity` with [`identity`](crate::identity), and pass the
    /// senders that paired earlier as `paired`. The returned channel reports
    /// what happens.
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    pub fn start(
        identity: Identity,
        paired: Vec<Controller>,
        at: SocketAddr,
    ) -> Result<(Self, Heard<Incoming>)> {
        Self::start_with_clock(identity, paired, at, Clock::system())
    }

    /// As `start`, timing the senders by `clock`.
    pub(crate) fn start_with_clock(
        identity: Identity,
        paired: Vec<Controller>,
        at: SocketAddr,
        clock: Clock,
    ) -> Result<(Self, Heard<Incoming>)> {
        let id = identity.id().to_owned();
        let (incoming, heard) = network::events::events();
        let shared = Arc::new(Shared {
            accessory: Mutex::new(Accessory::new(identity, paired)),
            pairing: Mutex::default(),
            connections: Connections::new(LIMITS),
            incoming,
            answer_within: Mutex::new(ANSWER),
            clock,
        });
        let serving = Arc::clone(&shared);
        let listening = Listening::start(
            at,
            "plays receiver",
            (Arc::clone(&shared.connections), shared.clock.clone()),
            |_| true,
            move |taken| {
                if let Err(err) = converse(&serving, &taken) {
                    log::info!("the connection of a sender at {} ended: {err}", taken.from);
                }
                serving.release(taken.number());
            },
        )?;
        own(&id);
        let receiver = Self {
            shared,
            listening,
            id: Own(id),
        };
        Ok((receiver, heard))
    }

    /// Returns the id of the receiver.
    pub fn id(&self) -> &str {
        &self.id.0
    }

    /// Give the app `limit` to answer each request, in place of `ANSWER`.
    #[cfg(test)]
    pub(crate) fn answer_within(&self, limit: Duration) {
        *lock(&self.shared.answer_within) = limit;
    }

    /// Returns the port of the receiver.
    pub fn port(&self) -> u16 {
        self.listening.address().port()
    }

    /// Returns the paired senders, with the oldest first.
    pub fn paired(&self) -> Vec<Controller> {
        lock(&self.shared.accessory).paired().to_vec()
    }

    /// Removes the pairing with the sender `id`, and closes its connections.
    ///
    /// A connected sender gets [`Event::Forgotten`]. All other senders get
    /// [`pairing::Error::Forgotten`] when they connect again. Returns `false`
    /// if there was no such pairing.
    pub fn forget(&self, id: &str) -> bool {
        self.shared.forget(id)
    }

    /// Stops the pairing that shows a PIN now, because the user refused it.
    ///
    /// The receiver reports [`Incoming::PinDone`], and shows no other PIN for
    /// some time. Returns `false` if no pairing was in progress.
    pub fn refuse_pairing(&self) -> bool {
        let number = {
            let mut pairing = lock(&self.shared.pairing);
            let Pairing { asking, waits, .. } = &mut *pairing;
            let Some(asking) = asking.as_mut().filter(|asking| !asking.cancelled) else {
                return false;
            };
            asking.cancelled = true;
            waits.cancelled(asking.from, self.shared.clock.now());
            asking.number
        };
        if let Some(open) = self.shared.connections.open().get(&number) {
            open.close();
        }
        true
    }
}

/// Pairing, in plain frames, till pair-verify gives a secret, then what
/// the sender asks. The connection was `taken` then, and is let go of if its
/// sender isn't verified in time, however much it says.
fn converse(shared: &Shared, taken: &Taken<Verified>) -> Result<()> {
    let (stream, number) = (&*taken.stream, taken.number());
    let mut plain = Deadline::with_clock(stream, shared.clock.clone());
    plain.start_from(taken.at, UNVERIFIED);
    let mut typing = false;
    let mut verifying = Verifying::default();
    while let Some((kind, message)) = read_frame(&mut plain)? {
        match kind {
            Kind::Setup => {
                let reply = shared.setup(number, taken.from, &message)?;
                write_frame(&mut plain, Kind::Setup, &reply)?;
                let typed = typing;
                typing = holder(lock(&shared.pairing).asking.as_ref()) == Some(number);
                if typing != typed {
                    plain.start(if typing { TYPING } else { UNVERIFIED });
                }
            }
            Kind::Verify => {
                let (reply, outcome) = lock(&shared.accessory).verify(&mut verifying, &message)?;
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

/// A sender pairing: its connection, by number, where that's from, and the
/// name it says; and whether the user cancelled it.
struct Asking {
    number: u64,
    from: IpAddr,
    name: Option<String>,
    cancelled: bool,
}

/// The pairings that came to nothing since one was last done: those the
/// user cancelled, and, by address, those whose sender left with the PIN
/// shown. Each window that shows one is in the way of what's played here,
/// so another isn't shown at once.
#[derive(Default)]
struct Waits {
    cancelled: u32,
    /// Till when no one is shown a PIN, once the user cancelled one.
    everyone: Option<Instant>,
    left: HashMap<IpAddr, (u32, Instant)>,
}

impl Waits {
    /// The user cancelled the pairing of the sender at `from`.
    fn cancelled(&mut self, from: IpAddr, now: Instant) {
        self.left(from, now);
        if self.everyone.is_some_and(|until| until + MAX_WAIT <= now) {
            self.cancelled = 0;
        }
        self.everyone = Some(now + longer(AFTER_CANCEL, self.cancelled));
        self.cancelled = self.cancelled.saturating_add(1);
    }

    /// The sender at `from` went, or took too long, with its PIN shown.
    fn left(&mut self, from: IpAddr, now: Instant) {
        self.left.retain(|_, (_, until)| *until + MAX_WAIT > now);
        let (times, until) = self.left.entry(from).or_insert((0, now));
        *times = times.saturating_add(1);
        *until = match times.checked_sub(LEFT_FREE + 1) {
            Some(before) => now + longer(AFTER_LEFT, before),
            None => now,
        };
    }

    /// Whether the sender at `from` is to wait for a PIN.
    fn hold(&self, from: IpAddr, now: Instant) -> bool {
        self.everyone.is_some_and(|until| now < until)
            || self.left.get(&from).is_some_and(|(_, until)| now < *until)
    }
}

/// `first`, doubled `times` over, up to `MAX_WAIT`.
fn longer(first: Duration, times: u32) -> Duration {
    first
        .saturating_mul(1u32.checked_shl(times).unwrap_or(u32::MAX))
        .min(MAX_WAIT)
}

/// The senders pairing.
#[derive(Default)]
struct Pairing {
    /// The pair-setup that has the PIN.
    asking: Option<Asking>,
    /// The wrong PINs since a pairing was last done (`MAX_WRONG_PINS`).
    wrong: u32,
    /// What those that came to nothing have the next wait for.
    waits: Waits,
}

/// The connection of the pairing that has the PIN, if one has.
fn holder(pairing: Option<&Asking>) -> Option<u64> {
    pairing.map(|asking| asking.number)
}

/// The name that pair-setup's M1 `tlv` says, as it's shown; none where
/// it says none, or one that shows as nothing.
fn said_name(tlv: &Tlv) -> Option<String> {
    let said = tlv.get(Tag::Name)?;
    Some(shown(&String::from_utf8_lossy(said), MAX_NAME)).filter(|name| !name.is_empty())
}

impl Shared {
    /// The answer to pair-setup `message` from connection `number`, at
    /// `from`. Its M1 has a PIN made and shown, unless another connection's
    /// pairing has one; only that connection takes the steps after. After
    /// `MAX_WRONG_PINS` wrong PINs in a row, no PIN is shown, nor while
    /// those that came to nothing have it wait (`Waits`).
    fn setup(&self, number: u64, from: IpAddr, message: &[u8]) -> Result<Vec<u8>> {
        let tlv = Tlv::decode(message)?;
        let step = tlv.state();
        let mut pairing = lock(&self.pairing);
        let next = step.unwrap_or_default().saturating_add(1);
        if (pairing.asking.as_ref())
            .is_some_and(|asking| asking.number == number && asking.cancelled)
        {
            return Ok(refuse(next, AUTHENTICATION));
        }
        match (step, holder(pairing.asking.as_ref())) {
            (Some(1), Some(holder)) if holder != number => return Ok(refuse(2, BUSY)),
            (Some(1), Some(_)) => {}
            (Some(1), None) if pairing.wrong >= MAX_WRONG_PINS => {
                return Ok(refuse(2, MAX_TRIES));
            }
            (Some(1), None) if pairing.waits.hold(from, self.clock.now()) => {
                log::info!("{from} is shown no PIN yet, as pairings came to nothing");
                return Ok(refuse(2, BACKOFF));
            }
            (Some(1), None) => {
                let pin = format!("{:04}", rand::random_range(0..10_000));
                lock(&self.accessory).offer_pin(&pin);
                let name = said_name(&tlv);
                pairing.asking = Some(Asking {
                    number,
                    from,
                    name: name.clone(),
                    cancelled: false,
                });
                self.incoming.send(Incoming::Pin { pin, from: name });
            }
            (_, holder) if holder != Some(number) => {
                return Ok(refuse(next, AUTHENTICATION));
            }
            _ => {}
        }
        let (reply, outcome) = lock(&self.accessory).setup(message)?;
        if step == Some(3) {
            // Tried, right or wrong: the PIN is spent.
            self.incoming.send(Incoming::PinDone);
            if Tlv::decode(&reply)?.get(Tag::Error).is_some() {
                pairing.asking = None;
                pairing.wrong += 1;
            }
        }
        let asked = if step == Some(5) {
            pairing.asking.take()
        } else {
            None
        };
        if let Outcome::Paired(sender) = outcome {
            pairing.wrong = 0;
            pairing.waits = Waits::default();
            let name = asked.and_then(|asking| asking.name);
            self.incoming.send(Incoming::Paired { sender, name });
        }
        Ok(reply)
    }

    /// Connection `number` ended: a PIN it had is shown no more.
    fn release(&self, number: u64) {
        let mut pairing = lock(&self.pairing);
        if let Some(asking) = pairing.asking.take_if(|asking| asking.number == number) {
            let mut accessory = lock(&self.accessory);
            let shown = accessory.has_pin();
            accessory.withdraw_pin();
            if shown {
                if !asking.cancelled {
                    pairing.waits.left(asking.from, self.clock.now());
                }
                self.incoming.send(Incoming::PinDone);
            }
        }
    }

    /// Take the sender paired as `id` no more, and end its connections,
    /// telling it so on each: whether it was paired.
    fn forget(&self, id: &str) -> bool {
        let forgot = lock(&self.accessory).forget(id);
        for open in self.connections.open().values() {
            if let Some((_, writer)) = open.of.as_ref().filter(|(sender, _)| sender == id) {
                // Gone already, it hears nothing.
                writer.say(&Said::Forgot);
                writer.end();
            }
        }
        forgot
    }

    /// Whether `sender` is paired with.
    fn knows(&self, sender: &str) -> bool {
        lock(&self.accessory)
            .paired()
            .iter()
            .any(|controller| controller.id == sender)
    }
}

fn refuse(state: u8, code: u8) -> Vec<u8> {
    Tlv::new()
        .byte(Tag::State, state)
        .byte(Tag::Error, code)
        .encode()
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
    if !shared.knows(&sender) {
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
                let limit = *lock(&shared.answer_within);
                answer(&asks, command, id, writer, limit)?;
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
    let answered = Arc::new(Mutex::new(false));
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
    let mut refused = lock(&answered);
    if *refused {
        // The app answered as its time ran out.
        drop(refused);
        return wrote(heard.recv().unwrap_or(false));
    }
    *refused = true;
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
