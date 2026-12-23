//! The side that's cast to: a listener that takes senders, each
//! connection on a thread of its own. A sender not paired gets only
//! pairing. When one asks to pair, a PIN is made for it, which the app
//! shows, and the sender tries it once. A sender paired verifies, says who
//! it is, and then what it asks goes to the app, which answers each
//! (`Asked`); the app tells it what happens as it plays (`Tells`). Each is
//! put in a line to be written on a thread of its own, so the sender hears
//! them in that order, and the app never waits for one that doesn't read:
//! with `OUTBOX` lines waiting, its connection ends.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::events::{Events, Receiver as Heard};
use network::http::Deadline;
use network::{Accepted, lock};
use pairing::channel::{Keys, Sealed};
use pairing::tlv8::{Tag, Tlv};
use pairing::{Accessory, Controller, Identity, Outcome, Verifying};
use serde::Deserialize;
use serde_json::Value;

use crate::browser::{disown, own};
use crate::error::{Error, Result};
use crate::message::{Command, Event, MOST_NAME, Opening, Said, Status, shown};
use crate::wire::{self, Kind, Lines, line, read_frame, write_frame};

/// The most connections at once, and the most from one address, so that one
/// device doesn't take them all: more are let go of as they come.
const MOST_CONNECTIONS: usize = 16;
const MOST_FROM_ONE: usize = 8;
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

/// The wrong PINs in a row after which it pairs no more, till it's made
/// again: so a guess at a PIN of 4 digits pairs one time in 1,000 at most.
pub const MOST_WRONG_PINS: u32 = 10;

/// How many PINs an address may ask for and leave, before it waits for the
/// next: as someone who closes the wrong window does.
const LEFT_FREE: u32 = 2;
/// How long it waits then, and everyone after the user cancels a pairing:
/// twice as long after each one more, up to `MOST_WAIT`.
const AFTER_LEFT: Duration = Duration::from_secs(10);
const AFTER_CANCEL: Duration = Duration::from_secs(30);
const MOST_WAIT: Duration = Duration::from_secs(3600);

/// The error codes of pairing messages refusing.
const AUTHENTICATION: u8 = 2;
const BACKOFF: u8 = 3;
const MAX_TRIES: u8 = 5;
const BUSY: u8 = 7;

/// What a receiver hears, for the app.
pub enum Incoming {
    /// A sender asks to pair: show this PIN till `PinDone`, with the name
    /// it says it has, if any, which nothing proves.
    Pin { pin: String, from: Option<String> },
    /// Show the PIN no more: it was tried, or the sender went.
    PinDone,
    /// A sender paired: keep it, for the next `Receiver::start`, with
    /// the name it said as it asked, if any.
    Paired {
        sender: Controller,
        name: Option<String>,
    },
    /// A sender paired with connected.
    Connected(Connection),
    /// A sender asked to be forgotten, proven as it, and was: let go of
    /// what's kept of it. It pairs again with a PIN.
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

/// A sender paired with, connected: what it asks, and how to tell it
/// what happens. Its requests end as the connection does.
pub struct Connection {
    /// Its pairing id, which `Receiver::forget` takes.
    pub sender: String,
    /// What it calls itself, as it's shown.
    pub name: String,
    /// The version of Plays it is.
    pub version: String,
    pub commands: Heard<Asked>,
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

/// Tells a sender what happens.
#[derive(Clone)]
pub struct Tells(Writer);

impl Tells {
    /// Tell it `event`, without waiting: whether it's told, as far as is
    /// known here. `Event::Gone` isn't: it's
    /// what the sender makes of the connection ending. Nor is
    /// `Event::Forgotten`, which forgetting it tells (`Receiver::forget`).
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

/// A request for the app to answer, in time: one it lets go of is
/// refused. The app doesn't wait for the answer to be written, and what it
/// tells after it (`Tells`) comes after it.
pub struct Asked {
    /// Checked (`Command::checked`).
    pub command: Command,
    answer: Answer,
}

impl Asked {
    pub fn done(self) {
        let re = self.answer.re;
        self.answer.give(&Said::Done { re });
    }

    /// Answer with `status`, as it's sent (`sendable`).
    pub fn status(self, status: Status) {
        let re = self.answer.re;
        self.answer.give(&Said::Status {
            re,
            status: sendable(status),
        });
    }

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

/// A connection open now.
struct Live {
    stream: TcpStream,
    /// The address it's from.
    from: IpAddr,
    /// The sender verified on it, and what tells it what happens, once it
    /// said who it is.
    sender: Option<(String, Writer)>,
}

struct Shared {
    accessory: Mutex<Accessory>,
    /// The pair-setup that has the PIN.
    pairing: Mutex<Option<Asking>>,
    /// The wrong PINs since a pairing was last done (`MOST_WRONG_PINS`),
    /// counted with `pairing` held.
    wrong: AtomicU32,
    /// What pairings that came to nothing have the next wait for, looked at
    /// with `pairing` held.
    waits: Mutex<Waits>,
    connections: Mutex<HashMap<u64, Live>>,
    incoming: Events<Incoming>,
    stop: AtomicBool,
    next: AtomicU64,
    /// How long the app has to answer a request: `ANSWER`, but in tests.
    answer_within: Mutex<Duration>,
    clock: Clock,
}

/// Takes senders, as long as it's kept.
pub struct Receiver {
    shared: Arc<Shared>,
    id: String,
    port: u16,
    /// Where the listener is woken from, to stop.
    wake: SocketAddr,
    listener: Option<JoinHandle<()>>,
}

impl Receiver {
    /// Listen at `at` as `identity` (`crate::identity`), taking the
    /// senders it `paired` with before. What it hears comes over the
    /// channel.
    pub fn start(
        identity: Identity,
        paired: Vec<Controller>,
        at: SocketAddr,
    ) -> Result<(Self, Heard<Incoming>)> {
        Self::start_by(identity, paired, at, Clock::system())
    }

    /// As `start`, timing the senders by `clock`.
    pub(crate) fn start_by(
        identity: Identity,
        paired: Vec<Controller>,
        at: SocketAddr,
        clock: Clock,
    ) -> Result<(Self, Heard<Incoming>)> {
        let listener = TcpListener::bind(at)?;
        let address = listener.local_addr()?;
        let id = identity.id().to_owned();
        let (incoming, heard) = network::events::events();
        let shared = Arc::new(Shared {
            accessory: Mutex::new(Accessory::new(identity, paired)),
            pairing: Mutex::new(None),
            wrong: AtomicU32::new(0),
            waits: Mutex::default(),
            connections: Mutex::default(),
            incoming,
            stop: AtomicBool::new(false),
            next: AtomicU64::new(1),
            answer_within: Mutex::new(ANSWER),
            clock,
        });
        let thread = thread::Builder::new()
            .name("plays receiver".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || listen(&listener, &shared)
            })?;
        own(&id);
        let wake = match address.ip() {
            IpAddr::V4(ip) if ip.is_unspecified() => (Ipv4Addr::LOCALHOST, address.port()).into(),
            IpAddr::V6(ip) if ip.is_unspecified() => (Ipv6Addr::LOCALHOST, address.port()).into(),
            _ => address,
        };
        let receiver = Self {
            shared,
            id,
            port: address.port(),
            wake,
            listener: Some(thread),
        };
        Ok((receiver, heard))
    }

    /// Its id, as its advert gives it.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Give the app `limit` to answer each request, in place of `ANSWER`.
    #[cfg(test)]
    pub(crate) fn answer_within(&self, limit: Duration) {
        *lock(&self.shared.answer_within) = limit;
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The senders paired with, oldest first.
    pub fn paired(&self) -> Vec<Controller> {
        lock(&self.shared.accessory).paired().to_vec()
    }

    /// Take the sender paired as `id` no more, and end its connections,
    /// telling it it's forgotten (`Event::Forgotten`) on each: whether it
    /// was paired. One not connected hears it as it next connects
    /// (`pairing::Error::Forgotten`).
    pub fn forget(&self, id: &str) -> bool {
        self.shared.forget(id)
    }

    /// End the pairing that shows a PIN now, as the user turned it down:
    /// its sender's connection ends, and the PIN is shown no more
    /// (`Incoming::PinDone`), nor another for a while. Whether one did.
    pub fn refuse_pairing(&self) -> bool {
        let number = {
            let mut pairing = lock(&self.shared.pairing);
            let Some(asking) = pairing.as_mut().filter(|asking| !asking.cancelled) else {
                return false;
            };
            asking.cancelled = true;
            lock(&self.shared.waits).cancelled(asking.from, self.shared.clock.now());
            asking.number
        };
        if let Some(live) = lock(&self.shared.connections).get(&number) {
            let _ = live.stream.shutdown(Shutdown::Both);
        }
        true
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Wakes the listener where it waits for the next.
        let _ = TcpStream::connect_timeout(&self.wake, WRITE);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        for live in lock(&self.shared.connections).values() {
            let _ = live.stream.shutdown(Shutdown::Both);
        }
        disown(&self.id);
    }
}

/// Take connections till told to stop, each on a thread of its own.
fn listen(listener: &TcpListener, shared: &Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stop.load(Ordering::Relaxed) {
            break;
        }
        let (stream, taken) = match stream {
            Ok(stream) => (Accepted::from(stream), shared.clock.now()),
            Err(err) => {
                log::warn!("can't take a sender: {err}");
                // As when out of files: not again at once.
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let from = match stream.peer_addr() {
            Ok(from) => from.ip().to_canonical(),
            Err(err) => {
                log::info!("a sender went as it was taken: {err}");
                continue;
            }
        };
        let Some(place) = shared.take(&stream, from) else {
            continue;
        };
        let serving = thread::Builder::new()
            .name("plays receiver connection".into())
            .spawn(move || {
                let (shared, number) = (&*place.shared, place.number);
                if let Err(err) = converse(shared, &stream, number, from, taken) {
                    log::info!("the connection of a sender at {from} ended: {err}");
                }
                shared.release(number);
                // Its place is another's once the sender hears it ended.
                drop(place);
                drop(stream);
            });
        if let Err(err) = serving {
            log::warn!("can't take a sender at {from}: {err}");
        }
    }
}

/// An open connection's place among them, given back once dropped.
struct Place {
    shared: Arc<Shared>,
    number: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        lock(&self.shared.connections).remove(&self.number);
    }
}

/// Pairing, in plain frames, till pair-verify gives a secret, then what
/// the sender asks. The connection was `taken` then, and is let go of if its
/// sender isn't verified in time, however much it says.
fn converse(
    shared: &Shared,
    stream: &TcpStream,
    number: u64,
    from: IpAddr,
    taken: Instant,
) -> Result<()> {
    let mut plain = Deadline::timed_by(stream, shared.clock.clone());
    plain.start_from(taken, UNVERIFIED);
    let mut typing = false;
    let mut verifying = Verifying::default();
    while let Some((kind, message)) = read_frame(&mut plain)? {
        match kind {
            Kind::Setup => {
                let reply = shared.setup(number, from, &message)?;
                write_frame(&mut plain, Kind::Setup, &reply)?;
                let typed = typing;
                typing = holder(lock(&shared.pairing).as_ref()) == Some(number);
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
        if self.everyone.is_some_and(|until| until + MOST_WAIT <= now) {
            self.cancelled = 0;
        }
        self.everyone = Some(now + longer(AFTER_CANCEL, self.cancelled));
        self.cancelled = self.cancelled.saturating_add(1);
    }

    /// The sender at `from` went, or took too long, with its PIN shown.
    fn left(&mut self, from: IpAddr, now: Instant) {
        self.left.retain(|_, (_, until)| *until + MOST_WAIT > now);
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

/// `first`, doubled `times` over, up to `MOST_WAIT`.
fn longer(first: Duration, times: u32) -> Duration {
    first
        .saturating_mul(1u32.checked_shl(times).unwrap_or(u32::MAX))
        .min(MOST_WAIT)
}

/// The connection of the pairing that has the PIN, if one has.
fn holder(pairing: Option<&Asking>) -> Option<u64> {
    pairing.map(|asking| asking.number)
}

/// The name that pair-setup's M1 `tlv` says, as it's shown; none where
/// it says none, or one that shows as nothing.
fn said_name(tlv: &Tlv) -> Option<String> {
    let said = tlv.get(Tag::Name)?;
    Some(shown(&String::from_utf8_lossy(said), MOST_NAME)).filter(|name| !name.is_empty())
}

impl Shared {
    /// A place for `stream`, from `from`, unless too many are open.
    fn take(self: &Arc<Self>, stream: &TcpStream, from: IpAddr) -> Option<Place> {
        let kept = stream
            .try_clone()
            .inspect_err(|err| log::warn!("can't take a sender at {from}: {err}"))
            .ok()?;
        let mut open = lock(&self.connections);
        let theirs = open.values().filter(|live| live.from == from).count();
        if open.len() >= MOST_CONNECTIONS || theirs >= MOST_FROM_ONE {
            log::info!(
                "a sender at {from} isn't taken: {} connections are open, {theirs} its own",
                open.len()
            );
            return None;
        }
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        open.insert(
            number,
            Live {
                stream: kept,
                from,
                sender: None,
            },
        );
        Some(Place {
            shared: Arc::clone(self),
            number,
        })
    }

    /// The answer to pair-setup `message` from connection `number`, at
    /// `from`. Its M1 has a PIN made and shown, unless another connection's
    /// pairing has one; only that connection takes the steps after. After
    /// `MOST_WRONG_PINS` wrong PINs in a row, no PIN is shown, nor while
    /// those that came to nothing have it wait (`Waits`).
    fn setup(&self, number: u64, from: IpAddr, message: &[u8]) -> Result<Vec<u8>> {
        let tlv = Tlv::decode(message)?;
        let step = tlv.state();
        let mut pairing = lock(&self.pairing);
        let next = step.unwrap_or_default().saturating_add(1);
        if (pairing.as_ref()).is_some_and(|asking| asking.number == number && asking.cancelled) {
            return Ok(refuse(next, AUTHENTICATION));
        }
        match (step, holder(pairing.as_ref())) {
            (Some(1), Some(holder)) if holder != number => return Ok(refuse(2, BUSY)),
            (Some(1), Some(_)) => {}
            (Some(1), None) if self.wrong.load(Ordering::Relaxed) >= MOST_WRONG_PINS => {
                return Ok(refuse(2, MAX_TRIES));
            }
            (Some(1), None) if lock(&self.waits).hold(from, self.clock.now()) => {
                log::info!("{from} is shown no PIN yet, as pairings came to nothing");
                return Ok(refuse(2, BACKOFF));
            }
            (Some(1), None) => {
                let pin = format!("{:04}", rand::random_range(0..10_000));
                lock(&self.accessory).offer_pin(&pin);
                let name = said_name(&tlv);
                *pairing = Some(Asking {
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
                *pairing = None;
                self.wrong.fetch_add(1, Ordering::Relaxed);
            }
        }
        let asked = if step == Some(5) {
            pairing.take()
        } else {
            None
        };
        if let Outcome::Paired(sender) = outcome {
            self.wrong.store(0, Ordering::Relaxed);
            *lock(&self.waits) = Waits::default();
            let name = asked.and_then(|asking| asking.name);
            self.incoming.send(Incoming::Paired { sender, name });
        }
        Ok(reply)
    }

    /// Connection `number` ended: a PIN it had is shown no more.
    fn release(&self, number: u64) {
        let mut pairing = lock(&self.pairing);
        if let Some(asking) = pairing.take_if(|asking| asking.number == number) {
            let mut accessory = lock(&self.accessory);
            let shown = accessory.has_pin();
            accessory.withdraw_pin();
            if shown {
                if !asking.cancelled {
                    lock(&self.waits).left(asking.from, self.clock.now());
                }
                self.incoming.send(Incoming::PinDone);
            }
        }
    }

    /// Take the sender paired as `id` no more, and end its connections,
    /// telling it so on each: whether it was paired.
    fn forget(&self, id: &str) -> bool {
        let forgot = lock(&self.accessory).forget(id);
        for live in lock(&self.connections).values() {
            if let Some((_, writer)) = live.sender.as_ref().filter(|(sender, _)| sender == id) {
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
    if let Some(live) = lock(&shared.connections).get_mut(&number) {
        live.sender = Some((sender.clone(), writer.clone()));
    }
    if !shared.knows(&sender) {
        return Ok(());
    }
    writer.say_in_turn(&Said::Done { re: id })?;
    let (asks, commands) = network::events::events();
    shared.incoming.send(Incoming::Connected(Connection {
        sender,
        name: shown(&name, MOST_NAME),
        version: shown(&version, MOST_NAME),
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
mod tests;
