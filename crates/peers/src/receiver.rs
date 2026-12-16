//! The side that's cast to: a listener that takes senders, each
//! connection on a thread of its own. A sender not paired gets only
//! pairing. When one asks to pair, a PIN is made for it, which the app
//! shows, and the sender tries it once. A sender paired verifies, says who
//! it is, and then what it asks goes to the app, which answers each
//! (`Asked`); the app tells it what happens as it plays (`Tells`).

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use network::events::{Events, Receiver as Heard};
use network::{Accepted, lock};
use pairing::channel::Sealed;
use pairing::tlv8::{Tag, Tlv};
use pairing::{Accessory, Controller, Identity, Outcome, Verifying};
use serde::Deserialize;
use serde_json::Value;

use crate::browser::{disown, own};
use crate::error::{Error, Result};
use crate::message::{Command, Event, Opening, Said, Status, shown};
use crate::wire::{self, Kind, Lines, read_frame, write_frame, write_line};

/// The most connections at once: more are let go of as they come.
const MOST_CONNECTIONS: usize = 16;
/// How long a sender pairing may take over a step: a while for the step
/// after the PIN is shown, which it's typed for.
const PAIRING_STEP: Duration = Duration::from_secs(30);
const TYPING: Duration = Duration::from_secs(300);
/// How long a verified sender may say nothing: it asks where the cast is
/// far more often.
const IDLE: Duration = Duration::from_secs(300);
/// How long the other side has to take what's written.
const WRITE: Duration = Duration::from_secs(5);
/// How long the app has to answer a request.
const ANSWER: Duration = Duration::from_secs(10);
/// The longest name or version a sender is shown by, in characters.
const MOST_NAME: usize = 64;

/// The wrong PINs in a row after which it pairs no more, till it's made
/// again: so a guess at a PIN of 4 digits pairs one time in 1,000 at most.
pub const MOST_WRONG_PINS: u32 = 10;

/// The error codes of pairing messages refusing.
const AUTHENTICATION: u8 = 2;
const MAX_TRIES: u8 = 5;
const BUSY: u8 = 7;

/// What a receiver hears, for the app.
pub enum Incoming {
    /// A sender asks to pair: show this PIN till `PinDone`.
    Pin(String),
    /// Show the PIN no more: it was tried, or the sender went.
    PinDone,
    /// A sender paired: keep it, for the next `Receiver::start`.
    Paired(Controller),
    /// A sender paired with connected.
    Connected(Connection),
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pin(_) => f.write_str("Pin"),
            Self::PinDone => f.write_str("PinDone"),
            Self::Paired(controller) => f.debug_tuple("Paired").field(&controller.id).finish(),
            Self::Connected(connection) => f.debug_tuple("Connected").field(connection).finish(),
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

type Writer = Arc<Mutex<Sealed<TcpStream>>>;

/// Tells a sender what happens.
#[derive(Clone)]
pub struct Tells(Writer);

impl Tells {
    /// Tell it `event`: whether it was told. `Event::Gone` isn't: it's
    /// what the sender makes of the connection ending.
    pub fn tell(&self, event: &Event) -> bool {
        let said = match event {
            Event::Ended => Said::Ended,
            Event::Stopped => Said::Stopped,
            Event::Replaced => Said::Replaced,
            Event::Failed(why) => Said::Failed { why: why.clone() },
            Event::Gone => return false,
        };
        write_line(&mut *lock(&self.0), &said).is_ok()
    }
}

/// A request for the app to answer, in time: one it lets go of is
/// refused.
pub struct Asked {
    /// Checked (`Command::checked`).
    pub command: Command,
    answer: mpsc::Sender<Said>,
}

impl Asked {
    pub fn done(self) {
        let _ = self.answer.send(Said::Done { re: 0 });
    }

    /// Answer with `status`: a position that isn't a finite number as 0,
    /// and such a duration as none, as JSON has no such numbers and the
    /// sender would hear none of it.
    pub fn status(self, status: Status) {
        let status = Status {
            position: Some(status.position)
                .filter(|position| position.is_finite())
                .unwrap_or_default(),
            duration: status.duration.filter(|duration| duration.is_finite()),
            ..status
        };
        let _ = self.answer.send(Said::Status { re: 0, status });
    }

    pub fn refuse(self, why: impl Into<String>) {
        let _ = self.answer.send(Said::Refused {
            re: 0,
            why: why.into(),
        });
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
    /// The sender verified on it.
    sender: Option<String>,
}

struct Shared {
    accessory: Mutex<Accessory>,
    /// The connection whose pair-setup has the PIN, by number.
    pairing: Mutex<Option<u64>>,
    /// The wrong PINs since a pairing was last done (`MOST_WRONG_PINS`),
    /// counted with `pairing` held.
    wrong: AtomicU32,
    connections: Mutex<HashMap<u64, Live>>,
    incoming: Events<Incoming>,
    stop: AtomicBool,
    next: AtomicU64,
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
        let listener = TcpListener::bind(at)?;
        let address = listener.local_addr()?;
        let id = identity.id().to_owned();
        let (incoming, heard) = network::events::events();
        let shared = Arc::new(Shared {
            accessory: Mutex::new(Accessory::new(identity, paired)),
            pairing: Mutex::new(None),
            wrong: AtomicU32::new(0),
            connections: Mutex::default(),
            incoming,
            stop: AtomicBool::new(false),
            next: AtomicU64::new(1),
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

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The senders paired with, oldest first.
    pub fn paired(&self) -> Vec<Controller> {
        lock(&self.shared.accessory).paired().to_vec()
    }

    /// Take the sender paired as `id` no more, and end its connections:
    /// whether it was paired.
    pub fn forget(&self, id: &str) -> bool {
        let forgot = lock(&self.shared.accessory).forget(id);
        for live in lock(&self.shared.connections).values() {
            if live.sender.as_deref() == Some(id) {
                let _ = live.stream.shutdown(Shutdown::Both);
            }
        }
        forgot
    }

    /// End the pairing that shows a PIN now, as the user turned it down:
    /// its sender's connection ends, and the PIN is shown no more
    /// (`Incoming::PinDone`). Whether one did.
    pub fn refuse_pairing(&self) -> bool {
        let Some(number) = *lock(&self.shared.pairing) else {
            return false;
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
        let stream = match stream {
            Ok(stream) => Accepted::from(stream),
            Err(err) => {
                log::warn!("can't take a sender: {err}");
                // As when out of files: not again at once.
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let number = shared.next.fetch_add(1, Ordering::Relaxed);
        {
            let mut connections = lock(&shared.connections);
            let Ok(clone) = stream.try_clone() else {
                continue;
            };
            if connections.len() >= MOST_CONNECTIONS {
                continue;
            }
            connections.insert(
                number,
                Live {
                    stream: clone,
                    sender: None,
                },
            );
        }
        let serving = thread::Builder::new()
            .name("plays receiver connection".into())
            .spawn({
                let shared = Arc::clone(shared);
                move || serve(&shared, &stream, number)
            });
        if serving.is_err() {
            lock(&shared.connections).remove(&number);
        }
    }
}

fn serve(shared: &Shared, stream: &TcpStream, number: u64) {
    if let Err(err) = converse(shared, stream, number) {
        log::info!("a sender's connection ended: {err}");
    }
    shared.release(number);
    lock(&shared.connections).remove(&number);
}

/// Pairing, in plain frames, till pair-verify gives a secret, then what
/// the sender asks.
fn converse(shared: &Shared, stream: &TcpStream, number: u64) -> Result<()> {
    stream.set_read_timeout(Some(PAIRING_STEP))?;
    stream.set_write_timeout(Some(WRITE))?;
    let mut plain = stream;
    let mut verifying = Verifying::default();
    while let Some((kind, message)) = read_frame(&mut plain)? {
        match kind {
            Kind::Setup => {
                let reply = shared.setup(number, &message)?;
                write_frame(&mut plain, Kind::Setup, &reply)?;
                let typing = *lock(&shared.pairing) == Some(number);
                stream.set_read_timeout(Some(if typing { TYPING } else { PAIRING_STEP }))?;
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

impl Shared {
    /// The answer to pair-setup `message` from connection `number`. Its
    /// M1 has a PIN made and shown, unless another connection's pairing
    /// has one; only that connection takes the steps after. After
    /// `MOST_WRONG_PINS` wrong PINs in a row, no PIN is shown.
    fn setup(&self, number: u64, message: &[u8]) -> Result<Vec<u8>> {
        let step = Tlv::decode(message)?.state();
        let mut pairing = lock(&self.pairing);
        match (step, *pairing) {
            (Some(1), Some(holder)) if holder != number => return Ok(refuse(2, BUSY)),
            (Some(1), Some(_)) => {}
            (Some(1), None) if self.wrong.load(Ordering::Relaxed) >= MOST_WRONG_PINS => {
                return Ok(refuse(2, MAX_TRIES));
            }
            (Some(1), None) => {
                let pin = format!("{:04}", rand::random_range(0..10_000));
                lock(&self.accessory).offer_pin(&pin);
                *pairing = Some(number);
                self.incoming.send(Incoming::Pin(pin));
            }
            (_, holder) if holder != Some(number) => {
                let next = step.unwrap_or_default().saturating_add(1);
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
        if step == Some(5) {
            *pairing = None;
        }
        if let Outcome::Paired(controller) = outcome {
            self.wrong.store(0, Ordering::Relaxed);
            self.incoming.send(Incoming::Paired(controller));
        }
        Ok(reply)
    }

    /// Connection `number` ended: a PIN it had is shown no more.
    fn release(&self, number: u64) {
        let mut pairing = lock(&self.pairing);
        if *pairing == Some(number) {
            *pairing = None;
            let mut accessory = lock(&self.accessory);
            let shown = accessory.has_pin();
            accessory.withdraw_pin();
            if shown {
                self.incoming.send(Incoming::PinDone);
            }
        }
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
    let mut lines = Lines::new(Sealed::new(stream.try_clone()?, keys));
    let writer: Writer = Arc::new(Mutex::new(Sealed::new(stream.try_clone()?, keys)));
    let Some(line) = lines.next()? else {
        return Ok(());
    };
    let (id, hello) = request(&line)?;
    let Opening::Hello { name, version } =
        hello.map_err(|why| Error::protocol(format!("a sender's first words: {why}")))?;
    // Forgotten as it verified, it's let go of here.
    if let Some(live) = lock(&shared.connections).get_mut(&number) {
        live.sender = Some(sender.clone());
    }
    if !shared.knows(&sender) {
        return Ok(());
    }
    write_line(&mut *lock(&writer), &Said::Done { re: id })?;
    let (asks, commands) = network::events::events();
    shared.incoming.send(Incoming::Connected(Connection {
        sender,
        name: shown(&name, MOST_NAME),
        version: shown(&version, MOST_NAME),
        commands,
        tells: Tells(Arc::clone(&writer)),
    }));
    while let Some(line) = lines.next()? {
        let (id, command) = request::<Command>(&line)?;
        let stop = matches!(command, Ok(Command::Stop));
        let said = match command.and_then(Command::checked) {
            Err(why) => Said::Refused { re: id, why },
            Ok(command) => answered(&asks, command, id),
        };
        write_line(&mut *lock(&writer), &said)?;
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

/// What the app answers `command`, as numbered `id`.
fn answered(asks: &Events<Asked>, command: Command, id: u64) -> Said {
    let (answer, answer_heard) = mpsc::channel();
    if !asks.send(Asked { command, answer }) {
        return Said::Refused {
            re: id,
            why: "it isn't playing what's cast".into(),
        };
    }
    match answer_heard.recv_timeout(ANSWER) {
        Ok(Said::Status { status, .. }) => Said::Status { re: id, status },
        Ok(Said::Refused { why, .. }) => Said::Refused { re: id, why },
        Ok(_) => Said::Done { re: id },
        Err(_) => Said::Refused {
            re: id,
            why: "it didn't answer".into(),
        },
    }
}

#[cfg(test)]
#[path = "tests/receiver_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/receiver.rs"]
mod tests;
