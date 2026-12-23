//! What sound and video sessions share: the control connection, paired
//! and encrypted where the receiver wants it; with AirPlay 2, the session
//! set up on it, the event connection the receiver talks back on,
//! encrypted as the control connection is, and feedback every two seconds
//! that keeps it all alive, which AirPlay 1 has in OPTIONS instead. Also
//! the answers to the receiver's clock requests, and commands: property
//! lists in a property list, as both sides send them. A session goes by a
//! clock it's given, the system's in the app: what it waits for, it waits
//! for on that clock, so a test steps it.

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::events::Events;
use network::lock;
use network::sync::Stop;
use plist::{Dictionary, Value};

use crate::channel::{self, Sealed};
use crate::connection::{Connection, REPLY_TIMEOUT, Request};
use crate::credentials::Credentials;
use crate::device::{Device, Pairing};
use crate::error::{Error, Result};
use crate::message::{Message, Reader};
use crate::property_list;
use crate::remote::{Asking, Command, Remote};
use crate::rtp;
use pairing::hex::uuid;

/// How long after one feedback the next goes.
pub(crate) const FEEDBACK: Duration = Duration::from_secs(2);
/// How often threads waiting on the network look up to see if they are to
/// stop.
const POLL: Duration = Duration::from_millis(100);
/// The most of the receiver's answers kept for whoever asks. One command
/// asks at a time, so any more are to commands given up on, or that
/// nobody asked, each up to a message long.
const MOST_ANSWERS: usize = 4;

/// Who is sending, as receivers show it.
#[derive(Clone, Debug)]
pub struct Sender {
    pub name: String,
    /// What receivers know it by, in a MAC address's form. `new` makes one
    /// up; kept and given back, receivers know it again.
    pub id: String,
    /// Where its speakers ask it to play, pause and so on, if anywhere.
    pub remote: Option<Arc<Remote>>,
}

impl Sender {
    /// `name`, with a new id.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            id: new_id(),
            remote: None,
        }
    }

    /// As it is, its speakers asking at `remote`.
    pub fn answering_at(self, remote: Arc<Remote>) -> Self {
        Self {
            remote: Some(remote),
            ..self
        }
    }
}

impl Default for Sender {
    fn default() -> Self {
        Self::new("AirPlay")
    }
}

/// A MAC address at random, marked as one for a single device that's made
/// up rather than a network card's own: its first byte `x2`, `x6`, `xA` or
/// `xE`.
fn new_id() -> String {
    let mut bytes: [u8; 6] = rand::random();
    bytes[0] = (bytes[0] & 0xFC) | 0x02;
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// What a session says as it goes, over its channel.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    /// The receiver asks for this, by its own buttons, its touch or its
    /// remote.
    Command(Command),
    /// The receiver was set to this volume, 0 to 1, by its own buttons, its
    /// touch or its remote.
    Volume(f32),
    /// The receiver went away, or ended the session.
    Gone,
}

/// A session's connection and the threads that keep it. Dropped, the
/// threads stop and the connections close, once they have.
pub(crate) struct Control {
    connection: Arc<Mutex<Connection>>,
    /// To close the connection without waiting for whoever holds it.
    control_stream: Option<TcpStream>,
    /// The secret pairing gave, for the other connections' keys.
    pub secret: Option<Vec<u8>>,
    /// The RTSP session, once SETUP says it.
    pub rtsp_session: Option<String>,
    pub remote: SocketAddr,
    /// Where we answer the receiver's clock requests.
    pub timing_port: u16,
    /// What the session goes by: the system's, but in tests.
    clock: Clock,
    /// Told as the session stops, which its threads end on.
    stop: Arc<Stop>,
    /// Whether the session's threads saw the receiver go, or end the
    /// session.
    gone: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    /// To unblock the event thread.
    event_stream: Option<TcpStream>,
    pub events: Events<Event>,
    /// Its place at the sender's remote control, while it has one.
    asking: Option<Asking>,
    /// Who the session is to the receiver: SETUP's `sessionUUID`, which
    /// each command says too.
    pub session_uuid: String,
    /// The receiver's answers to commands that ask, from the event thread,
    /// which takes `answer_to`; waited for on the session's clock.
    answers: clock::Receiver<Dictionary>,
    answer_to: Option<clock::SyncSender<Dictionary>>,
}

impl Control {
    /// Connect, and pair as `device` wants: with `credentials`, or
    /// transiently, with its password as the PIN where it has one on
    /// AirPlay 2, giving it its password where it asks for one. The
    /// session goes by `clock`.
    pub fn connect(
        device: &Device,
        credentials: Option<&Credentials>,
        clock: Clock,
    ) -> Result<(Self, network::events::Receiver<Event>)> {
        let mut connection = Connection::open_by(&device.addresses, clock.clone())?;
        connection.has_password = device.pairing() == Pairing::Password;
        // A password for a receiver with one, a pairing for any other, as
        // what's kept from before it was set otherwise isn't.
        let credentials =
            credentials.filter(|credentials| credentials.is_password() == connection.has_password);
        connection.digest = credentials.and_then(Credentials::digest).map(str::to_owned);
        let paired = credentials.and_then(Credentials::pairing);
        let secret = match (paired, device.pairing()) {
            (Some(paired), _) => Some(connection.verify(paired)?),
            (None, Pairing::Pin) => return Err(Error::NeedsPin),
            (None, Pairing::Password) => match connection.digest.clone() {
                None => return Err(Error::NeedsPassword),
                // Its password is the PIN of transient pairing.
                Some(password) if device.airplay2() => {
                    Some(connection.pair_with_password(&password)?)
                }
                Some(_) => None,
            },
            (None, Pairing::Transient) => Some(connection.pair_transient()?),
            (None, Pairing::None) => None,
        };
        let stop = Arc::new(Stop::default());
        let timing = UdpSocket::bind((connection.local, 0))?;
        let timing_port = timing.local_addr()?.port();
        let receiver_ip = connection.remote.ip();
        let (events, receiver) = network::events::events();
        let (answer_to, answers) = clock::sync_channel(MOST_ANSWERS, &clock);
        let control = Self {
            remote: connection.remote,
            control_stream: connection.tcp().and_then(|tcp| tcp.try_clone().ok()),
            connection: Arc::new(Mutex::new(connection)),
            secret,
            rtsp_session: None,
            timing_port,
            threads: vec![spawn(
                "airplay timing",
                answer_timing(timing, receiver_ip, Arc::clone(&stop)),
            )?],
            clock,
            stop,
            gone: Arc::default(),
            event_stream: None,
            events,
            asking: None,
            session_uuid: uuid(),
            answers,
            answer_to: Some(answer_to),
        };
        Ok((control, receiver))
    }

    /// Have the receiver ask at `remote` from the next request on: what it
    /// asks comes as the session's events, till the session ends.
    pub fn answer_to(&mut self, remote: &Remote) {
        let asking = remote.listen(self.events.clone());
        self.connection().answer_to(remote.id(), asking.token);
        self.asking = Some(asking);
    }

    pub fn connection(&self) -> MutexGuard<'_, Connection> {
        lock(&self.connection)
    }

    /// The clock the session goes by.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Whether the receiver talks back on an event connection, where it
    /// answers what's asked on a remote-control stream.
    pub fn hears(&self) -> bool {
        self.event_stream.is_some()
    }

    /// Whether the receiver went away or ended the session, as far as the
    /// session's threads saw.
    pub fn gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }

    /// Take the receiver as gone, as when it takes no more of what it's
    /// sent on another connection: it isn't asked to end the session.
    pub fn lost(&self) {
        went(&self.gone, &self.events);
    }

    /// The session's URI, for its RTSP requests.
    pub fn uri(&self) -> String {
        self.connection().uri()
    }

    /// Send `request`, which is to succeed, with the session's header.
    pub fn exchange(&self, request: Request) -> Result<Message> {
        let request = match &self.rtsp_session {
            Some(session) => request.header("Session", session),
            None => request,
        };
        let response = self.connection().exchange(request)?;
        Ok(response)
    }

    /// AirPlay 2's first SETUP: who we are, and where our clock is. Then
    /// the event connection it gives, and feedback.
    pub fn setup(&mut self, sender: &Sender) -> Result<()> {
        self.setup_timed(sender, false)
    }

    /// As `setup`, for a stream timed by PTP: by the speaker's clock,
    /// which it's told we follow, from this computer's address.
    pub fn setup_by_ptp(&mut self, sender: &Sender) -> Result<()> {
        self.setup_timed(sender, true)
    }

    fn setup_timed(&mut self, sender: &Sender, ptp: bool) -> Result<()> {
        let local = self.connection().local;
        let mut body = Dictionary::new();
        let mut put = |key: &str, value: Value| {
            body.insert(key.to_owned(), value);
        };
        put("deviceID", sender.id.clone().into());
        put("macAddress", sender.id.clone().into());
        put("sessionUUID", self.session_uuid.clone().into());
        if ptp {
            put("timingProtocol", "PTP".into());
            put("timingPeerInfo", Value::Dictionary(peer(local)));
            put(
                "timingPeerList",
                Value::Array(vec![Value::Dictionary(peer(local))]),
            );
        } else {
            put(
                "timingPort",
                Value::Integer(u64::from(self.timing_port).into()),
            );
            put("timingProtocol", "NTP".into());
        }
        put("isMultiSelectAirPlay", true.into());
        put("groupContainsGroupLeader", false.into());
        put("model", "iPhone14,3".into());
        put("name", sender.name.clone().into());
        put("osBuildVersion", "20F66".into());
        put("osName", "iPhone OS".into());
        put("osVersion", "16.5".into());
        put("senderSupportsRelay", false.into());
        put("sourceVersion", "690.7.1".into());
        put("statsCollectionEnabled", false.into());
        let uri = self.uri();
        let response = self.exchange(Request::rtsp("SETUP", uri).plist(Value::Dictionary(body)))?;
        if let Some(session) = response.header("Session") {
            self.rtsp_session = Some(session.to_owned());
        }
        let answer = response.dictionary()?;
        if let Some(port) = unsigned(answer.get("eventPort")).filter(|port| *port != 0) {
            self.listen_for_events(port as u16)?;
        }
        // Without an event connection nothing answers: what asks is told
        // so at once, rather than waiting for an answer.
        self.answer_to = None;
        self.keep_alive(|| Request::rtsp("POST", "/feedback"))
    }

    /// Tell the speaker who its PTP clock is shared with: itself and us,
    /// by address, as SETPEERSX does for one that takes it (features bit
    /// 52), or SETPEERS.
    pub fn set_peers(&self, peers: &[IpAddr], extended: bool) -> Result<()> {
        let (method, peers) = if extended {
            let peers = peers.iter().map(|ip| Value::Dictionary(peer(*ip)));
            ("SETPEERSX", peers.collect())
        } else {
            let peers = peers.iter().map(|ip| Value::String(ip.to_string()));
            ("SETPEERS", peers.collect())
        };
        let uri = self.uri();
        self.exchange(Request::rtsp(method, uri).plist(Value::Array(peers)))?;
        Ok(())
    }

    /// Connect to where the receiver talks back, and answer it: encrypted
    /// once paired, and plain where it isn't, as an AirPlay 1 TV open to
    /// everyone gives it.
    fn listen_for_events(&mut self, port: u16) -> Result<()> {
        let address = SocketAddr::new(self.remote.ip(), port);
        // It may not be listening yet.
        let mut tries = 0;
        let stream = loop {
            match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
                Ok(stream) => break stream,
                Err(err) if tries < 4 => {
                    log::debug!("airplay: event connection: {err}; again");
                    tries += 1;
                    thread::sleep(Duration::from_millis(250));
                }
                Err(err) => return Err(err.into()),
            }
        };
        let keys = self.secret.as_deref().map(channel::events);
        self.event_stream = Some(stream.try_clone()?);
        let (stop, gone) = (Arc::clone(&self.stop), Arc::clone(&self.gone));
        let events = self.events.clone();
        let answers = self.answer_to.take();
        let clock = self.clock.clone();
        let attached = clock.now();
        self.threads.push(spawn("airplay events", move || {
            let listening = Listening {
                stop: &stop,
                gone: &gone,
                events: &events,
                answers: answers.as_ref(),
                clock: &clock,
                attached,
            };
            match keys {
                Some(keys) => answer_events(Sealed::new(stream, keys), &listening),
                None => answer_events(stream, &listening),
            }
        })?);
        Ok(())
    }

    /// Let go of the answers kept, to commands given up on or that nobody
    /// asked: before a command that asks, so its answer has room. How many.
    pub fn forget_answers(&self) -> usize {
        self.answers.try_iter().count()
    }

    /// The receiver's answer, on the event connection, to the command that
    /// asked with `id`; waited for as long as an answer is, on the
    /// session's clock, or till the connection closes.
    pub fn answer(&self, id: u64) -> Result<Dictionary> {
        let deadline = self.clock.now() + REPLY_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            match self.answers.recv_within(left) {
                Ok(answer) if unsigned(answer.get("messageID")) == Some(id) => return Ok(answer),
                // To a command given up on.
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Error::protocol("no answer on the event connection"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::protocol("no event connection to answer on"));
                }
            }
        }
    }

    /// Send `ask` `FEEDBACK` after the last on the session's clock, the
    /// first `FEEDBACK` from now, however late its thread first runs, as
    /// feedback (AirPlay 2) or OPTIONS (AirPlay 1, which has no event
    /// connection either); it going unanswered means the receiver is gone.
    /// Waiting for the next, the thread ends as soon as the session stops.
    pub fn keep_alive(&mut self, ask: fn() -> Request) -> Result<()> {
        let connection = Arc::clone(&self.connection);
        let (stop, gone) = (Arc::clone(&self.stop), Arc::clone(&self.gone));
        let events = self.events.clone();
        let clock = self.clock.clone();
        let mut due = clock.now() + FEEDBACK;
        self.threads.push(spawn("airplay keepalive", move || {
            while !clock.wait_until(due, &stop) {
                due = clock.now() + FEEDBACK;
                let sent = lock(&connection).exchange(ask());
                if let Err(err) = sent {
                    if !stop.stopped() {
                        log::info!("airplay: the receiver stopped answering: {err}");
                        went(&gone, &events);
                    }
                    break;
                }
            }
        })?);
        Ok(())
    }

    /// End the session: TEARDOWN, unless the receiver is gone or ended it,
    /// then what dropping it does.
    pub fn stop(self) {
        // Its threads are to take the connection closing as asked for.
        self.halt();
        if self.gone() {
            return;
        }
        let uri = self.uri();
        if let Err(err) = self.exchange(Request::rtsp("TEARDOWN", uri)) {
            log::debug!("airplay: teardown: {err}");
        }
    }

    /// Run `work` on a thread of the session's, stopped with it.
    pub fn spawn(
        &mut self,
        name: &str,
        work: impl FnOnce(Arc<Stop>) + Send + 'static,
    ) -> Result<()> {
        let stop = Arc::clone(&self.stop);
        self.threads.push(spawn(name, move || work(stop))?);
        Ok(())
    }

    /// Tell the session's threads to stop, waking those waiting on its
    /// clock: a stepped one, in tests, is woken to see it.
    fn halt(&self) {
        self.stop.stop();
        #[cfg(any(test, feature = "fake"))]
        self.clock.wake();
    }
}

impl Drop for Control {
    /// Stop the threads, closing the connections they wait on, and wait
    /// for them to end: whether the session was stopped, failed partway or
    /// was let go.
    fn drop(&mut self) {
        self.halt();
        for stream in [self.event_stream.take(), self.control_stream.take()]
            .into_iter()
            .flatten()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Say the receiver went away or ended the session, once, as both the
/// keepalive and the event connection may find it.
fn went(gone: &AtomicBool, events: &Events<Event>) {
    gone.store(true, Ordering::Relaxed);
    events.last(Event::Gone);
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>> {
    Ok(thread::Builder::new().name(name.to_owned()).spawn(work)?)
}

/// A number from a property list.
/// A PTP peer, as SETUP and SETPEERSX name one: its addresses, and what
/// it's known by, which is its address too.
fn peer(ip: IpAddr) -> Dictionary {
    let mut peer = Dictionary::new();
    peer.insert(
        "Addresses".into(),
        Value::Array(vec![Value::String(ip.to_string())]),
    );
    peer.insert("ID".into(), Value::String(ip.to_string()));
    peer
}

pub(crate) fn unsigned(value: Option<&Value>) -> Option<u64> {
    value?.as_unsigned_integer()
}

/// Answer the clock requests of the receiver, at `receiver`, until
/// stopped.
fn answer_timing(socket: UdpSocket, receiver: IpAddr, stop: Arc<Stop>) -> impl FnOnce() + Send {
    move || {
        let _ = socket.set_read_timeout(Some(POLL));
        let mut buffer = [0; 128];
        while !stop.stopped() {
            let Ok((n, from)) = socket.recv_from(&mut buffer) else {
                continue;
            };
            if let Some(reply) = timing_answer(receiver, from, &buffer[..n], rtp::ntp_now()) {
                let _ = socket.send_to(&reply, from);
            }
        }
    }
}

/// The answer to clock request `request` from `from`, the time now `now`:
/// none to anyone but the receiver, at `receiver`, as one that gives
/// another's address would have the answer sent there.
fn timing_answer(receiver: IpAddr, from: SocketAddr, request: &[u8], now: u64) -> Option<[u8; 32]> {
    if from.ip() != receiver {
        return None;
    }
    rtp::timing_reply(request, now)
}

/// A command, as it goes in a request's body: a property list, in one.
pub(crate) fn command_body(command: Dictionary) -> Value {
    let mut data = Vec::new();
    plist::to_writer_binary(&mut data, &Value::Dictionary(command))
        .expect("a property list writes");
    let mut params = Dictionary::new();
    params.insert("data".into(), Value::Data(data));
    let mut body = Dictionary::new();
    body.insert("params".into(), Value::Dictionary(params));
    Value::Dictionary(body)
}

/// The command in a request's body, if it holds one.
pub(crate) fn command_in(body: &[u8]) -> Option<Dictionary> {
    let body = property_list::read(body)?;
    let data = body
        .as_dictionary()?
        .get("params")?
        .as_dictionary()?
        .get("data")?
        .as_data()?;
    property_list::dictionary(data)
}

/// What the event thread tells: whether the session was stopped, and that
/// the receiver went, and answers to commands.
struct Listening<'a> {
    stop: &'a Stop,
    gone: &'a AtomicBool,
    events: &'a Events<Event>,
    answers: Option<&'a clock::SyncSender<Dictionary>>,
    /// What the session goes by, and when the event connection was made:
    /// what's asked soon after may be the receiver's own doing.
    clock: &'a Clock,
    attached: Instant,
}

/// How long after the event connection is made an Apple TV, woken by the
/// session, may pause it by itself as its TV turns on, with a pause that
/// carries no `params`, which one asked for by someone does.
const WAKING: Duration = Duration::from_secs(30);

/// Answer what the receiver sends on the event connection, until it
/// closes it or we stop: commands that say what it does, and answers to
/// ours, which go to whoever asked.
fn answer_events(mut stream: impl Read + Write, listening: &Listening<'_>) {
    let mut reader = Reader::default();
    while let Ok(Some(request)) = reader.read(&mut stream) {
        match command_in(&request.body) {
            Some(command) if command.get("kind").and_then(Value::as_string) == Some("response") => {
                // Past the most kept, nobody asked for it: let go.
                if let Some(answers) = listening.answers {
                    let _ = answers.try_send(command);
                }
            }
            Some(command)
                if command.get("type").and_then(Value::as_string) == Some("playbackState") =>
            {
                let state = command.get("name").and_then(Value::as_string);
                log::debug!(
                    "airplay: the receiver is {}",
                    state.unwrap_or("in another state")
                );
            }
            Some(command)
                if command.get("type").and_then(Value::as_string)
                    == Some("sendMediaRemoteCommand") =>
            {
                asked(&command, listening);
            }
            Some(command) => log::trace!("airplay: the receiver says {command:?}"),
            None => log::debug!("airplay: the receiver says {}", request.start),
        }
        let mut headers = vec![("Content-Length".to_owned(), "0".to_owned())];
        if let Some(cseq) = request.header("CSeq") {
            headers.push(("CSeq".to_owned(), cseq.to_owned()));
        }
        let reply = Message {
            start: "RTSP/1.0 200 OK".into(),
            headers,
            body: Vec::new(),
        };
        if stream.write_all(&reply.encode()).is_err() {
            break;
        }
    }
    if !listening.stop.stopped() {
        log::info!("airplay: the receiver closed the event connection");
        went(listening.gone, listening.events);
    }
}

/// The receiver asks for `command`, or tells its volume, as MediaRemote
/// does: told as the session's event, but a pause it makes by itself as it
/// wakes.
fn asked(command: &Dictionary, listening: &Listening<'_>) {
    let Some(asked) = Event::of_media_remote(command) else {
        log::debug!("airplay: the receiver asks for {command:?}, which is let be");
        return;
    };
    let waking = listening
        .clock
        .now()
        .saturating_duration_since(listening.attached)
        < WAKING;
    if asked == Event::Command(Command::Pause) && waking && !command.contains_key("params") {
        log::info!("airplay: the receiver paused as it woke, which is let be");
        return;
    }
    log::debug!("airplay: the receiver asks: {asked:?}");
    listening.events.send(asked);
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
