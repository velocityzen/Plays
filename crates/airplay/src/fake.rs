//! A pretend receiver on this computer, for tests: a TV that pairs with a
//! PIN or has a password, an AirPlay 1 TV open to everyone, asking for the
//! code it shows or with a password, an AirPlay 2 speaker open to
//! everyone, or an AirPlay 1 speaker, plain or encrypted. It pairs,
//! encrypts, answers as a receiver does, keeps every request, and turns
//! the sound it's sent back into samples, each packet with when it came on
//! a clock it's given. The TV queues what it's told to play on a
//! remote-control stream, as tvOS does, or, refusing the stream, is told
//! with `/play`, as the AirPlay 1 TV always is.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use network::clock::Clock;
use network::lock;
use network::sync::{Changing, Watched};
use plist::{Dictionary, Value};

use crate::channel::{Keys, Sealed};
use crate::connection::Link;
use crate::crypto;
use crate::device::{Device, Record};
use crate::digest;
use crate::message::{Message, Reader};
use crate::pairing::receiver::{Accessory, Outcome};
use crate::rsa::PrivateKey;
use crate::rtp::{self, receiver};
use crate::session::{command_body, command_in, unsigned};
use crate::video::{seconds, time};

/// What the fake is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An Apple TV, which pairs once with this PIN.
    Tv { pin: &'static str },
    /// An AirPlay 1 TV open to everyone, as an Apple TV 3: no pairing, yet
    /// AirPlay 2's session taken, with an event connection, plain; a
    /// remote-control stream answered with nothing, so it's told with
    /// `/play`; and its buffer said to be empty all the while it plays.
    OldTv,
    /// The AirPlay 1 TV set to ask for the code it shows, as an Apple TV 3
    /// set to Onscreen Code: paired with that code, and asked for it by
    /// HTTP Digest once on each connection, before all but pairing. It may
    /// show another (`show_code`).
    CodeTv { code: &'static str },
    /// The AirPlay 1 TV with a password, as an Apple TV 3 set to Require
    /// Password: asked for it by HTTP Digest once on each connection,
    /// before all but pairing, and never paired with. It may be changed
    /// (`change_password`).
    PasswordTv { password: &'static str },
    /// An Apple TV with a password, as tvOS 27 set to Require Password:
    /// transient pairing with the password as the PIN, never 3939, then as
    /// `Tv`. It may be changed (`change_password`).
    LockedTv { password: &'static str },
    /// An AirPlay 2 speaker, open to everyone: transient pairing.
    Speaker,
    /// An AirPlay 1 speaker: no pairing, unencrypted sound.
    OldSpeaker,
    /// An AirPlay 1 speaker that takes sound only encrypted, and doesn't say
    /// its features, as the first AirPort Express: the key comes wrapped
    /// with the fakes' own RSA key, which senders here know them by, rather
    /// than the AirPort's.
    EncryptedSpeaker,
}

impl Kind {
    fn airplay2(self) -> bool {
        !self.old_tv() && !matches!(self, Self::OldSpeaker | Self::EncryptedSpeaker)
    }

    /// Whether it's an AirPlay 1 TV, which takes AirPlay 2's session.
    fn old_tv(self) -> bool {
        matches!(
            self,
            Self::OldTv | Self::CodeTv { .. } | Self::PasswordTv { .. }
        )
    }
}

/// Where the fakes listen, so a sender here wraps keys for them with their
/// key.
static LISTENING: Mutex<Vec<SocketAddr>> = Mutex::new(Vec::new());

/// Whether a fake listens at `address`.
pub(crate) fn listens_at(address: SocketAddr) -> bool {
    lock(&LISTENING).contains(&address)
}

/// How sound comes to it.
#[derive(Clone, Copy, Debug)]
enum Encryption {
    None,
    /// AirPlay 2's: sealed with this key.
    Sealed([u8; 32]),
    /// AirPlay 1's: AES-128 CBC, each packet from the IV.
    Aes {
        key: [u8; crypto::BLOCK],
        iv: [u8; crypto::BLOCK],
    },
}

/// A request the fake was sent.
#[derive(Clone, Debug)]
pub struct Received {
    pub method: String,
    /// The URI as sent, query and all.
    pub uri: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Whether it came encrypted.
    pub sealed: bool,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The URI without its query.
    pub fn path(&self) -> &str {
        self.uri.split('?').next().unwrap_or_default()
    }

    /// A number in the query.
    pub fn query(&self, key: &str) -> Option<f64> {
        let (_, query) = self.uri.split_once('?')?;
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| value.parse().ok())
    }

    /// The body, a property list dictionary.
    pub fn dictionary(&self) -> Dictionary {
        Value::from_reader(std::io::Cursor::new(&self.body))
            .ok()
            .and_then(Value::into_dictionary)
            .unwrap_or_default()
    }

    /// The command it carries, if it's one for the remote-control stream.
    pub fn command(&self) -> Option<Dictionary> {
        command_in(&self.body)
    }
}

/// What it was told to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub url: String,
    /// Where it starts, in seconds.
    pub start: f64,
}

/// An audio packet it took.
#[derive(Clone, Debug)]
pub struct Packet {
    pub seq: u16,
    pub samples: Vec<i16>,
    /// When it came, on the fake's clock.
    pub at: Instant,
}

/// What the fake has been sent and says.
pub struct State {
    pub requests: Vec<Received>,
    /// Whether it showed its PIN.
    pub pin_shown: bool,
    /// What it was told to play, in order: with `/play`, or queued.
    pub items: Vec<Item>,
    /// The rates it was set to, and where it was sent, in order.
    pub rates: Vec<f64>,
    pub seeks: Vec<f64>,
    /// How many times it was asked what it's doing since it was last told
    /// what to play.
    pub asked: usize,
    /// The commands it was sent on its remote-control stream.
    pub commands: Vec<Dictionary>,
    /// Whether it refuses a remote-control stream, as a TV told what to
    /// play with `/play` does.
    pub no_queue: bool,
    /// Whether SETUP gives no event connection, though it takes a
    /// remote-control stream after, where answers would come.
    pub no_events: bool,
    /// What it answers `GET /info` with, before pairing too, as TVs with
    /// AirPlay built in do; none says nothing.
    pub info: Option<Dictionary>,
    /// Whether what it's given never comes, as when it can't fetch it: it
    /// says it isn't ready to play it, and nothing of why.
    pub never_ready: bool,
    /// How many times the queue is asked what it's doing before an item
    /// it's given is ready, as a TV takes a while to load one: none, ready
    /// at once, by default. An item set still before it's ready says it's
    /// loading, ready and still, till it's set a rate again, as tvOS does.
    pub ready_after: usize,
    /// Whether the item playing was set a rate since it was ready.
    rated_ready: bool,
    /// Whether it answers `/playback-info` with 500, as tvOS 18 and later
    /// do, playing nothing it was told to with `/play`.
    pub refuse_playback_info: bool,
    /// What it's doing with what plays, as `/playback-info` answers it, and
    /// the queue says it: empty once it went.
    pub playback: Dictionary,
    /// How long what it's told to play is, in seconds.
    pub duration: f64,
    pub volume_db: f32,
    /// The delay it says it adds, in frames (AirPlay 1).
    pub audio_latency: u32,
    /// Audio packets by RTP time.
    pub packets: BTreeMap<u32, Packet>,
    /// The sequence numbers of packets sent again.
    pub resent: Vec<u16>,
    /// Sync packets: RTP time less latency, NTP time, RTP time.
    pub syncs: Vec<(u32, u64, u32)>,
    /// The time it asked the sender's clock at, and the answer.
    pub timing: Option<(u64, Vec<u8>)>,
    /// The status of the answer to what it said on the event connection.
    pub event_reply: Option<u16>,
    /// How many commands it said there were answered.
    pub said: usize,
    /// Whether it refuses feedback, as a receiver that has lost the session
    /// does.
    pub refuse_feedback: bool,
    /// Whether it refuses RECORD, as one busy with another sender does.
    pub refuse_record: bool,
    /// Whether it turns pairing away, as a Mac does that lets only its own
    /// user's devices play to it.
    pub refuse_pairing: bool,
    /// Requests for this path, held unanswered while it's set: as a
    /// receiver answering late, once it's let go of.
    pub held: Option<&'static str>,
    /// Requests for this path, answered short of the answer's last byte
    /// while it's set: as a receiver that stops partway.
    pub cut: Option<&'static str>,
    /// Control connections taken, and those the sender closed since.
    pub connections: usize,
    pub closed: usize,
    /// Whether the sender closed the event connection.
    pub events_closed: bool,
    /// Whether the event connection, once the sender's on it, is held
    /// untaken while it's set: as a receiver slow to take it.
    pub events_held: bool,
    /// What it asks for by HTTP Digest: the code it shows, as
    /// `Kind::CodeTv`, or its password, as `Kind::PasswordTv`.
    digest: String,
    /// Where the sender's clock is.
    clock: Option<SocketAddr>,
    /// Where the sender takes resend requests, and the socket to ask from.
    resends: Option<(SocketAddr, Arc<UdpSocket>)>,
    /// How AirPlay 1's ANNOUNCE said sound comes.
    announced: Encryption,
    /// Its queue: each item's id, and where it starts. The first plays.
    queue: Vec<(String, f64)>,
}

impl State {
    /// The samples it was sent, in order.
    pub fn samples(&self) -> Vec<i16> {
        self.packets
            .values()
            .flat_map(|packet| packet.samples.iter().copied())
            .collect()
    }

    /// The requests with this method and path, query aside.
    pub fn requests(&self, method: &str, path: &str) -> Vec<&Received> {
        self.requests
            .iter()
            .filter(|request| request.method == method && request.path() == path)
            .collect()
    }
}

/// What a thread of the fake's waits on, which is woken when it goes
/// away.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Waits {
    /// A listener, for a connection.
    Listener(SocketAddr),
    /// A socket, for a packet.
    Socket(SocketAddr),
}

impl Waits {
    /// Wake what waits on it: a connection, or a packet of nothing.
    fn wake(self) {
        match self {
            Self::Listener(at) => {
                let _ = TcpStream::connect(at);
            }
            Self::Socket(at) => {
                if let Ok(socket) = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)) {
                    let _ = socket.send_to(&[], at);
                }
            }
        }
    }
}

/// The event connection, as the session it's for goes.
#[derive(Default)]
enum EventLink {
    /// Not yet: no session set up, or the sender not on it.
    #[default]
    Waiting,
    Open(TcpStream),
    /// The session ended: one the sender's on after is closed as it's
    /// taken.
    Ended,
}

/// The event connection's writing half, from its side.
type Writing = Box<dyn Write + Send>;

/// What it says to the sender on the event connection.
#[derive(Default)]
struct Outbox {
    /// The connection's writing half, once the sender's on it, and the
    /// last CSeq.
    link: Option<(Writing, u32)>,
    /// What's to be said once it is.
    queued: Vec<Dictionary>,
}

impl Outbox {
    /// Say `command`, or queue it till the sender's on the connection.
    fn say(&mut self, command: Dictionary) {
        match &mut self.link {
            Some((writing, cseq)) => {
                if let Err(err) = post(writing, cseq, Some(command)) {
                    log::debug!("fake receiver: saying: {err}");
                }
            }
            None => self.queued.push(command),
        }
    }
}

/// Post `command`, or nothing, as receivers do at first, on the event
/// connection: its answer comes to the thread that reads it.
fn post(writing: &mut Writing, cseq: &mut u32, command: Option<Dictionary>) -> io::Result<()> {
    *cseq += 1;
    let mut body = Vec::new();
    if let Some(command) = command {
        plist::to_writer_binary(&mut body, &command_body(command)).map_err(io::Error::other)?;
    }
    let message = Message {
        start: "POST /command RTSP/1.0".into(),
        headers: vec![
            ("CSeq".into(), cseq.to_string()),
            (
                "Content-Type".into(),
                "application/x-apple-binary-plist".into(),
            ),
            ("Content-Length".into(), body.len().to_string()),
        ],
        body,
    };
    writing.write_all(&message.encode())
}

struct Shared {
    kind: Kind,
    /// When packets come is read off it.
    clock: Clock,
    state: Watched<State>,
    accessory: Mutex<Accessory>,
    gone: AtomicBool,
    /// Its connections, to close when it goes away.
    streams: Mutex<Vec<TcpStream>>,
    /// The event connection, once the sender's on it.
    events: Mutex<EventLink>,
    /// What's said on it.
    outbox: Mutex<Option<Outbox>>,
    /// What its threads wait on, to be woken when it goes away.
    waiting: Watched<Vec<Waits>>,
}

impl Shared {
    fn state(&self) -> Changing<'_, State> {
        self.state.lock()
    }

    /// Have a thread wait on `waits` till it goes away, woken then; at
    /// once if it's gone.
    fn wait_on(&self, waits: Waits) {
        let mut waiting = self.waiting.lock();
        waiting.push(waits);
        if self.gone() {
            waits.wake();
        }
    }

    /// Take `waits` off what its threads wait on: once they're woken, if
    /// it's going away, so what it is isn't let go of before then.
    fn done_waiting(&self, waits: Waits) {
        self.waiting.lock().retain(|waiting| *waiting != waits);
    }

    /// Keep a connection to close when it goes away, or close it now if
    /// it's gone.
    fn keep(&self, stream: &TcpStream) {
        if let Ok(stream) = stream.try_clone() {
            lock(&self.streams).push(stream);
        }
        if self.gone() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }
}

pub struct FakeReceiver {
    address: SocketAddr,
    shared: Arc<Shared>,
}

impl FakeReceiver {
    pub fn start(kind: Kind) -> Self {
        Self::start_by(kind, Clock::system())
    }

    /// As `start`, when each packet comes read off `clock`: a test's, as
    /// it steps it.
    pub fn start_by(kind: Kind, clock: Clock) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for the fake");
        let address = listener.local_addr().expect("the fake's address");
        let pin = match kind {
            Kind::Tv { pin } => pin,
            Kind::CodeTv { code } => code,
            Kind::OldTv
            | Kind::PasswordTv { .. }
            | Kind::LockedTv { .. }
            | Kind::Speaker
            | Kind::OldSpeaker
            | Kind::EncryptedSpeaker => "",
        };
        let digest = match kind {
            Kind::PasswordTv { password } | Kind::LockedTv { password } => password,
            _ => pin,
        };
        let mut accessory = Accessory::new(id(kind), pin);
        if let Kind::LockedTv { password } = kind {
            accessory.set_password(password);
        }
        let shared = Arc::new(Shared {
            kind,
            clock,
            state: Watched::new(State {
                requests: Vec::new(),
                pin_shown: false,
                items: Vec::new(),
                rates: Vec::new(),
                seeks: Vec::new(),
                asked: 0,
                commands: Vec::new(),
                no_queue: false,
                no_events: false,
                info: None,
                never_ready: false,
                ready_after: 0,
                rated_ready: true,
                refuse_playback_info: false,
                playback: Dictionary::new(),
                duration: 60.0,
                volume_db: -15.0,
                audio_latency: 0,
                packets: BTreeMap::new(),
                resent: Vec::new(),
                syncs: Vec::new(),
                timing: None,
                event_reply: None,
                said: 0,
                refuse_feedback: false,
                refuse_record: false,
                refuse_pairing: false,
                held: None,
                cut: None,
                connections: 0,
                closed: 0,
                events_closed: false,
                events_held: false,
                digest: digest.to_owned(),
                clock: None,
                resends: None,
                announced: Encryption::None,
                queue: Vec::new(),
            }),
            accessory: Mutex::new(accessory),
            gone: AtomicBool::new(false),
            streams: Mutex::default(),
            events: Mutex::default(),
            outbox: Mutex::default(),
            waiting: Watched::default(),
        });
        let accepting = Arc::clone(&shared);
        let waits = Waits::Listener(address);
        shared.wait_on(waits);
        thread::spawn(move || {
            for stream in listener.incoming() {
                if accepting.gone() {
                    break;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                accepting.keep(&stream);
                accepting.state().connections += 1;
                let shared = Arc::clone(&accepting);
                thread::spawn(move || {
                    serve(stream, &shared);
                    shared.state().closed += 1;
                });
            }
            accepting.done_waiting(waits);
        });
        lock(&LISTENING).push(address);
        Self { address, shared }
    }

    /// The receiver as a browser finds it.
    pub fn device(&self) -> Device {
        let kind = self.shared.kind;
        let record = |instance: String, txt: &str| Record {
            instance,
            addresses: vec![self.address.ip()],
            port: self.address.port(),
            txt: txt
                .split(' ')
                .filter_map(|pair| pair.split_once('='))
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect::<HashMap<_, _>>(),
        };
        let id = id(kind);
        let raop_name = |name: &str| format!("{}@{name}", id.replace(':', ""));
        let device = match kind {
            Kind::Tv { .. } => Device::from_records(
                Some(&record(
                    "Fake TV".into(),
                    &format!(
                        "deviceid={id} features=0x4A7FDFD5,0x3C177FDE flags=0x644 model=AppleTV11,1"
                    ),
                )),
                Some(&record(raop_name("Fake TV"), "cn=0,1,2,3 et=0,3,5")),
            ),
            Kind::LockedTv { .. } => Device::from_records(
                Some(&record(
                    "Fake Locked TV".into(),
                    &format!(
                        "deviceid={id} features=0x4A7FDFD5,0x3C177FDE flags=0x4c4 model=AppleTV11,1"
                    ),
                )),
                Some(&record(raop_name("Fake Locked TV"), "cn=0,1,2,3 et=0,3,5")),
            ),
            Kind::OldTv => Device::from_records(
                Some(&record(
                    "Fake Old TV".into(),
                    &format!("deviceid={id} features=0x5A7FFFF7,0xE flags=0x44 model=AppleTV3,1"),
                )),
                Some(&record(raop_name("Fake Old TV"), "cn=0,1,2,3 et=0,3,5")),
            ),
            Kind::CodeTv { .. } => Device::from_records(
                Some(&record(
                    "Fake Coded TV".into(),
                    &format!(
                        "deviceid={id} features=0x5A7FFFF7,0xE flags=0x4c model=AppleTV3,1 pin=1"
                    ),
                )),
                Some(&record(
                    raop_name("Fake Coded TV"),
                    "cn=0,1,2,3 et=0,3,5 sf=0x4c",
                )),
            ),
            Kind::PasswordTv { .. } => Device::from_records(
                Some(&record(
                    "Fake Password TV".into(),
                    &format!(
                        "deviceid={id} features=0x5A7FFFF7,0xE flags=0xc4 model=AppleTV3,1 pw=1"
                    ),
                )),
                Some(&record(
                    raop_name("Fake Password TV"),
                    "cn=0,1,2,3 et=0,3,5 pw=true sf=0xc4",
                )),
            ),
            Kind::Speaker => Device::from_records(
                Some(&record(
                    "Fake Speaker".into(),
                    &format!(
                        "deviceid={id} features=0x445F8A00,0x1C340 flags=0x4 model=Speaker1,1"
                    ),
                )),
                None,
            ),
            Kind::OldSpeaker => Device::from_records(
                None,
                Some(&record(
                    raop_name("Fake Old Speaker"),
                    "ft=0x200 sf=0x0 am=AirPort10,115 cn=0,1 et=0,4",
                )),
            ),
            Kind::EncryptedSpeaker => Device::from_records(
                None,
                Some(&record(
                    raop_name("Fake AirPort"),
                    "txtvers=1 ch=2 cn=0,1 et=1 sr=44100 ss=16 tp=UDP am=AirPort4,107",
                )),
            ),
        };
        device.expect("the fake is a receiver")
    }

    /// Its state, to look at or change: changed, those waiting for it
    /// (`wait_for`) look again.
    pub fn state(&self) -> Changing<'_, State> {
        self.shared.state()
    }

    /// The ids of the senders paired with its PIN.
    pub fn paired(&self) -> Vec<String> {
        lock(&self.shared.accessory).paired()
    }

    /// Ask the sender for packets again, as a receiver missing them does.
    pub fn ask_again(&self, first: u16, count: u16) {
        let (to, socket) = self.state().resends.clone().expect("a stream set up");
        socket
            .send_to(&receiver::resend_request(first, count), to)
            .expect("a resend request sent");
    }

    /// Go off the network: every connection closed, and no more taken.
    pub fn go_away(&self) {
        if self.shared.gone.swap(true, Ordering::Relaxed) {
            return;
        }
        for stream in lock(&self.shared.streams).drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
        // Held while its threads wake, which let go of what they wait on
        // only then.
        let waiting = self.shared.waiting.lock();
        for waits in waiting.iter() {
            waits.wake();
        }
        drop(waiting);
        // Answers held are let go of, to a connection closed.
        drop(self.state());
    }

    /// Show another code, as the TV asking for it does after a while: the
    /// one it asks for, and pairs with, from now on.
    pub fn show_code(&self, code: &str) {
        self.state().digest = code.to_owned();
        lock(&self.shared.accessory).set_pin(code);
    }

    /// Ask for `password` from now on, as a TV whose password is changed.
    pub fn change_password(&self, password: &str) {
        self.state().digest = password.to_owned();
        if matches!(self.shared.kind, Kind::LockedTv { .. }) {
            lock(&self.shared.accessory).set_password(password);
        }
    }

    /// Say `command` on the event connection, once the sender's on it.
    pub fn say(&self, command: Dictionary) {
        if let Some(outbox) = lock(&self.shared.outbox).as_mut() {
            outbox.say(command);
        }
    }

    /// End the session, as a receiver does by closing the event
    /// connection: now, or as it's taken, if the sender's on it already
    /// and it's not taken yet.
    pub fn end_session(&self) {
        let link = std::mem::replace(&mut *lock(&self.shared.events), EventLink::Ended);
        if let EventLink::Open(stream) = link {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Whether the sender's clock answers, as it does while the session's
    /// threads run; not once nothing's there to.
    pub fn tells_the_time(&self) -> bool {
        let clock = self.state().clock.expect("a session set up");
        time_at(clock).is_some()
    }

    /// Wait for `done` to be true of its state, however long that takes:
    /// true once it is.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        self.shared.state.wait_until(done);
        true
    }
}

impl Drop for FakeReceiver {
    fn drop(&mut self) {
        self.go_away();
        lock(&LISTENING).retain(|address| *address != self.address);
    }
}

/// Made up, and not anyone's.
fn id(kind: Kind) -> &'static str {
    match kind {
        Kind::Tv { .. } => "02:00:00:00:00:01",
        Kind::Speaker => "02:00:00:00:00:02",
        Kind::OldSpeaker => "02:00:00:00:00:03",
        Kind::EncryptedSpeaker => "02:00:00:00:00:04",
        Kind::OldTv => "02:00:00:00:00:05",
        Kind::CodeTv { .. } => "02:00:00:00:00:06",
        Kind::PasswordTv { .. } => "02:00:00:00:00:07",
        Kind::LockedTv { .. } => "02:00:00:00:00:08",
    }
}

/// An answer: status, headers beyond the usual, body, and the secret to
/// encrypt with from the next request on.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    secret: Option<Vec<u8>>,
}

impl Reply {
    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            secret: None,
        }
    }

    fn ok() -> Self {
        Self::status(200)
    }

    fn body(mut self, content_type: &str, body: Vec<u8>) -> Self {
        self.headers
            .push(("Content-Type".into(), content_type.into()));
        self.body = body;
        self
    }

    fn header(mut self, name: &str, value: impl ToString) -> Self {
        self.headers.push((name.into(), value.to_string()));
        self
    }

    fn plist(self, dictionary: Dictionary) -> Self {
        let mut body = Vec::new();
        plist::to_writer_binary(&mut body, &Value::Dictionary(dictionary))
            .expect("a property list writes");
        self.body("application/x-apple-binary-plist", body)
    }
}

fn int(n: u64) -> Value {
    Value::Integer(n.into())
}

/// One connection: requests in, answers out, encrypted once paired.
fn serve(stream: TcpStream, shared: &Arc<Shared>) {
    let mut link = Link::timed_by(stream, shared.clock.clone());
    let mut reader = Reader::default();
    // The session's secret, for the event connection's keys.
    let mut secret: Option<Vec<u8>> = None;
    // What a TV that asks by HTTP Digest asks with, and whether it was
    // given what it asks for.
    let nonce = crate::hex::uuid();
    let mut let_in = false;
    while let Ok(Some(request)) = reader.read(&mut link) {
        let (method, uri, version) = request.words();
        let received = Received {
            method: method.to_owned(),
            uri: uri.to_owned(),
            headers: request.headers.clone(),
            body: request.body.clone(),
            sealed: matches!(link, Link::Sealed(_)),
        };
        shared.state().requests.push(received.clone());
        let reply = if asks_by_digest(shared, &received, &nonce, &mut let_in) {
            Reply::status(401).header(
                "WWW-Authenticate",
                format!("Digest realm=\"airplay\", nonce=\"{nonce}\""),
            )
        } else {
            answer(shared, &received, secret.as_deref())
        };
        let let_go = shared
            .state
            .wait_until(|state| shared.gone() || state.held != Some(received.path()));
        let cut = let_go.cut == Some(received.path());
        drop(let_go);
        let mut headers = vec![("Content-Length".to_owned(), reply.body.len().to_string())];
        if let Some(cseq) = request.header("CSeq") {
            headers.push(("CSeq".into(), cseq.into()));
        }
        headers.extend(reply.headers);
        let text = if reply.status < 300 { "OK" } else { "Refused" };
        let message = Message {
            start: format!("{version} {} {text}", reply.status),
            headers,
            body: reply.body,
        };
        let mut sent = message.encode();
        if cut {
            sent.pop();
        }
        if link.write_all(&sent).is_err() {
            break;
        }
        if let Some(paired) = reply.secret {
            let Link::Plain(stream) = link else { break };
            link = Link::Sealed(Sealed::new(stream, Keys::control(&paired).swapped()));
            secret = Some(paired);
        }
    }
}

/// Whether `request` is to be answered 401, asking by HTTP Digest for the
/// code it shows or its password: by a TV that asks for it, on a connection
/// not let in yet, for all but pairing. Given it, with `nonce`, the
/// connection is let in.
fn asks_by_digest(shared: &Shared, request: &Received, nonce: &str, let_in: &mut bool) -> bool {
    if *let_in
        || !matches!(shared.kind, Kind::CodeTv { .. } | Kind::PasswordTv { .. })
        || request.path().starts_with("/pair-")
    {
        return false;
    }
    let code = shared.state().digest.clone();
    let given = request
        .header("Authorization")
        .and_then(|header| header.strip_prefix("Digest "))
        .and_then(digest::fields)
        .unwrap_or_default();
    let field = |name: &str| {
        given
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    };
    let expected = digest::response(&request.method, &request.uri, "airplay", nonce, &code);
    *let_in = field("username") == Some(digest::USER)
        && field("nonce") == Some(nonce)
        && field("uri") == Some(request.uri.as_str())
        && field("response") == Some(expected.as_str());
    !*let_in
}

fn answer(shared: &Arc<Shared>, request: &Received, secret: Option<&[u8]>) -> Reply {
    let pairing = |result: crate::Result<(Vec<u8>, Outcome)>| match result {
        Ok((body, outcome)) => {
            let mut reply = Reply::ok().body("application/octet-stream", body);
            if let Outcome::Secret(secret) = outcome {
                reply.secret = Some(secret);
            }
            reply
        }
        Err(_) => Reply::status(470),
    };
    let kind = shared.kind;
    match (request.method.as_str(), request.path()) {
        ("POST", "/pair-pin-start" | "/pair-setup" | "/pair-verify")
            if shared.state().refuse_pairing =>
        {
            Reply::status(403)
        }
        ("POST", "/pair-pin-start") => {
            shared.state().pin_shown = true;
            Reply::ok()
        }
        ("POST", "/pair-setup") => {
            let transient = request.header("X-Apple-HKP") == Some("4");
            if transient && matches!(kind, Kind::Tv { .. }) {
                // A TV that wants its PIN doesn't pair for a session only.
                return Reply::status(470);
            }
            pairing(lock(&shared.accessory).setup(&request.body))
        }
        ("POST", "/pair-verify") => pairing(lock(&shared.accessory).verify(&request.body)),
        ("GET", "/info") => match shared.state().info.clone() {
            Some(info) => Reply::ok().plist(info),
            None => Reply::status(404),
        },
        // An AirPlay 2 receiver takes nothing else until paired.
        _ if !request.sealed && kind.airplay2() => Reply::status(403),
        ("ANNOUNCE", _) => announce(shared, request),
        ("SETUP", _) if request.header("Transport").is_some() => setup_v1(shared, request),
        ("SETUP", _) => setup(shared, request, secret),
        ("SET_PARAMETER", _) => {
            let text = String::from_utf8_lossy(&request.body);
            if let Some(db) = text
                .strip_prefix("volume:")
                .and_then(|db| db.trim().parse().ok())
            {
                shared.state().volume_db = db;
            }
            Reply::ok()
        }
        ("GET_PARAMETER", _) => {
            let db = shared.state().volume_db;
            Reply::ok().body(
                "text/parameters",
                format!("volume: {db:.6}\r\n").into_bytes(),
            )
        }
        ("POST", "/play" | "/rate" | "/scrub" | "/stop") | ("GET", "/playback-info") => {
            told(shared, request)
        }
        ("POST", "/command") => command(shared, request),
        ("POST", "/feedback") if shared.state().refuse_feedback => Reply::status(500),
        ("RECORD", _) if shared.state().refuse_record => Reply::status(453),
        ("RECORD" | "FLUSH" | "TEARDOWN" | "OPTIONS", _)
        | ("PUT", "/setProperty")
        | ("POST", "/feedback") => Reply::ok(),
        _ => Reply::status(404),
    }
}

/// AirPlay 1's ANNOUNCE: the stream, and the key its sound is encrypted
/// with if it is, wrapped with the fakes' key. One that takes sound only
/// encrypted refuses a stream without the key.
fn announce(shared: &Shared, request: &Received) -> Reply {
    let sdp = String::from_utf8_lossy(&request.body);
    let attribute = |name: &str| {
        sdp.lines().find_map(|line| {
            let value = line.strip_prefix("a=")?.strip_prefix(name)?;
            Some(value.strip_prefix(':')?.trim().to_owned())
        })
    };
    let block = |bytes: Vec<u8>| <[u8; crypto::BLOCK]>::try_from(bytes).ok();
    let key = attribute("rsaaeskey")
        .and_then(|text| crypto::unbase64(&text))
        .and_then(|wrapped| PrivateKey::fake().decrypt(&wrapped))
        .and_then(block);
    let iv = attribute("aesiv")
        .and_then(|text| crypto::unbase64(&text))
        .and_then(block);
    let announced = match (key, iv) {
        (Some(key), Some(iv)) => Encryption::Aes { key, iv },
        _ if shared.kind == Kind::EncryptedSpeaker => return Reply::status(400),
        _ => Encryption::None,
    };
    shared.state().announced = announced;
    Reply::ok()
}

/// AirPlay 1's SETUP: the sender's ports in the Transport header, ours in
/// the answer's.
fn setup_v1(shared: &Arc<Shared>, request: &Received) -> Reply {
    let transport = request.header("Transport").unwrap_or_default();
    let resends = transport
        .split(';')
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| *name == "control_port")
        .and_then(|(_, port)| port.parse::<u16>().ok());
    let announced = shared.state().announced;
    let (data, control) = take_sound(shared, announced, resends);
    let latency = shared.state().audio_latency;
    Reply::ok()
        .header(
            "Transport",
            format!(
                "RTP/AVP/UDP;unicast;mode=record;server_port={data};control_port={control};timing_port=0"
            ),
        )
        .header("Session", "1")
        .header("Audio-Latency", latency)
}

/// AirPlay 2's SETUP: first the session's, which has it ask the sender's
/// clock and gives an event connection; then the stream's, which gives
/// the ports sound goes to.
fn setup(shared: &Arc<Shared>, request: &Received, secret: Option<&[u8]>) -> Reply {
    let body = request.dictionary();
    let port = |dictionary: &Dictionary, key: &str| {
        dictionary
            .get(key)
            .and_then(Value::as_unsigned_integer)
            .and_then(|port| u16::try_from(port).ok())
    };
    let stream = body
        .get("streams")
        .and_then(Value::as_array)
        .and_then(|streams| streams.first())
        .and_then(Value::as_dictionary);
    if stream.is_some_and(|stream| unsigned(stream.get("type")) == Some(130)) {
        // It takes the stream, and gives it no id.
        if shared.kind.old_tv() {
            return Reply::ok().plist(Dictionary::new());
        }
        if !matches!(shared.kind, Kind::Tv { .. } | Kind::LockedTv { .. })
            || shared.state().no_queue
        {
            return Reply::status(400);
        }
        let mut answer = Dictionary::new();
        answer.insert("type".into(), int(130));
        answer.insert("streamID".into(), int(1));
        let mut streams = Dictionary::new();
        streams.insert(
            "streams".into(),
            Value::Array(vec![Value::Dictionary(answer)]),
        );
        return Reply::ok().plist(streams);
    }
    if let Some(stream) = stream {
        let key = stream
            .get("shk")
            .and_then(Value::as_data)
            .and_then(|key| <[u8; 32]>::try_from(key).ok());
        let encryption = key.map_or(Encryption::None, Encryption::Sealed);
        let (data, control) = take_sound(shared, encryption, port(stream, "controlPort"));
        let mut answer = Dictionary::new();
        answer.insert("type".into(), int(0x60));
        answer.insert("dataPort".into(), int(data.into()));
        answer.insert("controlPort".into(), int(control.into()));
        let mut streams = Dictionary::new();
        streams.insert(
            "streams".into(),
            Value::Array(vec![Value::Dictionary(answer)]),
        );
        return Reply::ok().plist(streams);
    }
    if let Some(port) = port(&body, "timingPort") {
        ask_the_time(shared, SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port));
    }
    let mut answer = Dictionary::new();
    // Encrypted once paired; the AirPlay 1 TV's plain, as it doesn't pair.
    let keys = match (secret, shared.kind) {
        (Some(secret), _) => Some(Some(Keys::events(secret).swapped())),
        (None, kind) if kind.old_tv() => Some(None),
        (None, _) => None,
    };
    if let Some(keys) = keys
        && !shared.state().no_events
    {
        let port = talk_back(shared, keys);
        answer.insert("eventPort".into(), int(port.into()));
    }
    answer.insert("timingPort".into(), int(0));
    Reply::ok().plist(answer)
}

/// What it's doing with an item it was just given, from `start`.
fn ready(start: f64, duration: f64, rate: f64) -> Dictionary {
    let mut playback = Dictionary::new();
    playback.insert("duration".into(), duration.into());
    playback.insert("position".into(), start.into());
    playback.insert("rate".into(), rate.into());
    playback.insert("readyToPlay".into(), true.into());
    playback
}

/// What a TV is told without the queue: what to play with `/play`, driven
/// with `/rate`, `/scrub` and `/stop`, and asked what it's doing with
/// `/playback-info`.
fn told(shared: &Shared, request: &Received) -> Reply {
    match (request.method.as_str(), request.path()) {
        ("POST", "/play") => {
            let body = request.dictionary();
            let mut state = shared.state();
            let url = body.get("Content-Location").and_then(Value::as_string);
            let real = |key: &str| body.get(key).and_then(Value::as_real);
            // An Apple TV 3 goes by the share of the length alone, and
            // starts at the start without it.
            let start = if shared.kind.old_tv() {
                real("Start-Position").map_or(0.0, |share| share * state.duration)
            } else {
                real("Start-Position-Seconds").unwrap_or(0.0)
            };
            let item = Item {
                url: url.unwrap_or_default().to_owned(),
                start,
            };
            state.items.push(item);
            state.asked = 0;
            let rate = body.get("rate").and_then(Value::as_real).unwrap_or(1.0);
            state.playback = ready(start, state.duration, rate);
            if shared.kind.old_tv() {
                // As an Apple TV 3 says, playing on.
                let playback = &mut state.playback;
                playback.insert("playbackBufferEmpty".into(), true.into());
                playback.insert("playbackLikelyToKeepUp".into(), true.into());
            }
            Reply::ok()
        }
        ("POST", "/rate") => {
            let rate = request.query("value").unwrap_or(0.0);
            let mut state = shared.state();
            state.rates.push(rate);
            state.playback.insert("rate".into(), rate.into());
            Reply::ok()
        }
        ("POST", "/scrub") => {
            let position = request.query("position").unwrap_or(0.0);
            let mut state = shared.state();
            state.seeks.push(position);
            state.playback.insert("position".into(), position.into());
            Reply::ok()
        }
        ("POST", "/stop") => {
            shared.state().playback = Dictionary::new();
            Reply::ok()
        }
        ("GET", "/playback-info") => {
            let mut state = shared.state();
            state.asked += 1;
            if state.refuse_playback_info {
                return Reply::status(500);
            }
            Reply::ok().plist(state.playback.clone())
        }
        _ => Reply::status(404),
    }
}

/// A command on the remote-control stream: what to play and how, and
/// what it's doing, which it answers on the event connection.
fn command(shared: &Shared, request: &Received) -> Reply {
    let Some(command) = command_in(&request.body) else {
        return Reply::status(400);
    };
    let string = |value: Option<&Value>| value.and_then(Value::as_string).map(str::to_owned);
    let named = |key: &str| {
        let item = command.get(key).and_then(Value::as_dictionary);
        string(item.and_then(|item| item.get("uuid")))
    };
    let mut state = shared.state();
    state.commands.push(command.clone());
    match string(command.get("type")).unwrap_or_default().as_str() {
        "insertPlayQueueItem" => {
            let item = command.get("item").and_then(Value::as_dictionary);
            let field = |key: &str| item.and_then(|item| item.get(key));
            let start = seconds(field("Start-Position")).unwrap_or(0.0);
            let url = string(field("Content-Location")).unwrap_or_default();
            state.items.push(Item { url, start });
            state.asked = 0;
            state
                .queue
                .push((string(field("uuid")).unwrap_or_default(), start));
            if state.queue.len() == 1 {
                state.playback = ready(start, state.duration, 0.0);
                state.rated_ready = false;
            }
        }
        "removePlayQueueItem" => {
            let at = named("item")
                .and_then(|uuid| state.queue.iter().position(|(queued, _)| *queued == uuid));
            if let Some(at) = at {
                state.queue.remove(at);
                if at == 0 {
                    let rate = state.playback.get("rate").and_then(Value::as_real);
                    state.playback = match state.queue.first() {
                        Some(&(_, start)) => ready(start, state.duration, rate.unwrap_or(0.0)),
                        None => Dictionary::new(),
                    };
                }
            }
        }
        "setRate" => {
            let rate = command.get("rate").and_then(Value::as_real).unwrap_or(0.0);
            state.rates.push(rate);
            state.playback.insert("rate".into(), rate.into());
            state.rated_ready |= state.asked >= state.ready_after;
        }
        // Only the item playing goes anywhere.
        "seek" if named("item") == state.queue.first().map(|(uuid, _)| uuid.clone()) => {
            if let Some(time) = seconds(command.get("time")) {
                state.seeks.push(time);
                state.playback.insert("position".into(), time.into());
            }
        }
        "playbackInfo" => {
            state.asked += 1;
            let mut answer = Dictionary::new();
            answer.insert("type".into(), "playbackInfo".into());
            answer.insert("kind".into(), "response".into());
            if let Some(id) = command.get("messageID") {
                answer.insert("messageID".into(), id.clone());
            }
            answer.insert("info".into(), Value::Dictionary(queue_info(&state)));
            drop(state);
            if let Some(outbox) = lock(&shared.outbox).as_mut() {
                outbox.say(answer);
            }
        }
        _ => {}
    }
    Reply::ok()
}

/// What it's doing, as the queue says it: what `/playback-info` would,
/// in its terms.
fn queue_info(state: &State) -> Dictionary {
    let playback = &state.playback;
    let mut info = Dictionary::new();
    if let Some((uuid, _)) = state.queue.first() {
        let mut item = Dictionary::new();
        item.insert("uuid".into(), uuid.clone().into());
        info.insert("item".into(), Value::Dictionary(item));
    }
    if playback.is_empty() {
        info.insert("playbackState".into(), "stopped".into());
        return info;
    }
    for key in ["error", "playbackBufferEmpty"] {
        if let Some(value) = playback.get(key) {
            info.insert(key.into(), value.clone());
        }
    }
    let ready = playback.get("readyToPlay").and_then(Value::as_boolean);
    let ready = ready.unwrap_or(false) && !state.never_ready && state.asked >= state.ready_after;
    info.insert("readyToPlay".into(), ready.into());
    // Till it's ready, it says no more, as tvOS does.
    if !ready {
        return info;
    }
    for key in ["position", "duration"] {
        if let Some(seconds) = playback.get(key).and_then(Value::as_real) {
            info.insert(key.into(), time(seconds));
        }
    }
    let rate = playback.get("rate").and_then(Value::as_real).unwrap_or(0.0);
    info.insert("rate".into(), rate.into());
    let said = match rate {
        rate if rate > 0.0 => "playing",
        _ if state.rated_ready => "paused",
        _ => "loading",
    };
    let said = playback
        .get("playbackState")
        .cloned()
        .unwrap_or(said.into());
    info.insert("playbackState".into(), said);
    info
}

/// Ask the sender's clock the time, and keep where it is and the answer.
fn ask_the_time(shared: &Shared, to: SocketAddr) {
    shared.state().clock = Some(to);
    if let Some(timing) = time_at(to) {
        shared.state().timing = Some(timing);
    }
}

/// When the clock at `to` was asked the time, and its answer; none if
/// nothing's there to answer.
fn time_at(to: SocketAddr) -> Option<(u64, Vec<u8>)> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    // Connected, a port nothing's at refuses the question, not leaves it.
    socket.connect(to).ok()?;
    let sent = rtp::ntp_now();
    socket.send(&receiver::timing_request(1, sent)).ok()?;
    let mut answer = [0; 64];
    let n = socket.recv(&mut answer).ok()?;
    Some((sent, answer[..n].to_vec()))
}

/// Listen for the event connection, encrypted with `keys` or plain; once
/// the sender's on it, say something, then what it's given to, keeping the
/// status of the sender's answers, until either side closes it.
fn talk_back(shared: &Arc<Shared>, keys: Option<Keys>) -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for events");
    let at = listener.local_addr().expect("the event port");
    *lock(&shared.outbox) = Some(Outbox::default());
    let waits = Waits::Listener(at);
    shared.wait_on(waits);
    // A session of its own, not yet ended.
    *lock(&shared.events) = EventLink::Waiting;
    let shared = Arc::clone(shared);
    thread::spawn(move || {
        let taken = listener.accept();
        shared.done_waiting(waits);
        let Ok((stream, _)) = taken else {
            return;
        };
        drop((shared.state).wait_until(|state| shared.gone() || !state.events_held));
        if shared.gone() {
            return;
        }
        shared.keep(&stream);
        {
            let mut link = lock(&shared.events);
            if matches!(*link, EventLink::Ended) {
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
            if let Ok(stream) = stream.try_clone() {
                *link = EventLink::Open(stream);
            }
        }
        let Ok(writing) = stream.try_clone() else {
            return;
        };
        {
            let mut outbox = lock(&shared.outbox);
            let outbox = outbox.get_or_insert_default();
            let mut writing: Writing = match keys {
                Some(keys) => Box::new(Sealed::new(writing, keys)),
                None => Box::new(writing),
            };
            let mut cseq = 0;
            let queued = std::mem::take(&mut outbox.queued);
            let said = std::iter::once(None).chain(queued.into_iter().map(Some));
            for command in said {
                if let Err(err) = post(&mut writing, &mut cseq, command) {
                    log::debug!("fake receiver: saying: {err}");
                }
            }
            outbox.link = Some((writing, cseq));
        }
        // Its answers, in turn: the first to saying nothing.
        let mut reading: Box<dyn Read> = match keys {
            Some(keys) => Box::new(Sealed::new(stream, keys)),
            None => Box::new(stream),
        };
        let mut reader = Reader::default();
        let mut answers = 0;
        while let Ok(Some(answer)) = reader.read(&mut reading) {
            let mut state = shared.state();
            state.event_reply = Some(answer.status());
            if answers > 0 {
                state.said += 1;
            }
            answers += 1;
        }
        shared.state().events_closed = true;
    });
    at.port()
}

/// An audio packet's sequence number, RTP time and samples.
fn open(packet: &[u8], encryption: &Encryption) -> Option<(u16, u32, Vec<i16>)> {
    let (seq, timestamp) = receiver::audio(packet)?;
    let payload = match encryption {
        Encryption::Sealed(key) => {
            // The header, the sealed samples, and the nonce's eight bytes.
            let sealed = packet.len().checked_sub(12 + 8)?;
            let (sealed, nonce) = packet[12..].split_at(sealed);
            crypto::open(key, nonce.try_into().ok()?, &packet[4..12], sealed).ok()?
        }
        Encryption::Aes { key, iv } => {
            let mut payload = packet[12..].to_vec();
            crypto::cbc_decrypt(key, iv, &mut payload);
            payload
        }
        Encryption::None => packet[12..].to_vec(),
    };
    Some((seq, timestamp, receiver::samples(&payload)))
}

/// Take sound on a data port and a control port, which it gives; `resends`
/// is where the sender takes requests to send packets again.
fn take_sound(shared: &Arc<Shared>, encryption: Encryption, resends: Option<u16>) -> (u16, u16) {
    let bind = || UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for sound");
    let data = bind();
    let control = Arc::new(bind());
    let ports = (
        data.local_addr().expect("the data port").port(),
        control.local_addr().expect("the control port").port(),
    );
    if let Some(port) = resends {
        shared.state().resends = Some((
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
            Arc::clone(&control),
        ));
    }
    let on_data = Arc::clone(shared);
    let waits = Waits::Socket(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), ports.0));
    shared.wait_on(waits);
    thread::spawn(move || {
        let mut buffer = [0; 2048];
        while let Ok(n) = data.recv(&mut buffer) {
            if on_data.gone() {
                break;
            }
            if let Some((seq, timestamp, samples)) = open(&buffer[..n], &encryption) {
                let at = on_data.clock.now();
                on_data
                    .state()
                    .packets
                    .insert(timestamp, Packet { seq, samples, at });
            }
        }
        on_data.done_waiting(waits);
    });
    let on_control = Arc::clone(shared);
    let waits = Waits::Socket(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), ports.1));
    shared.wait_on(waits);
    thread::spawn(move || {
        let mut buffer = [0; 2048];
        while let Ok(n) = control.recv(&mut buffer) {
            if on_control.gone() {
                break;
            }
            let packet = &buffer[..n];
            if let Some(sync) = receiver::sync(packet) {
                on_control.state().syncs.push(sync);
            } else if let Some(original) = receiver::resent(packet)
                && let Some((seq, _, _)) = open(original, &encryption)
            {
                on_control.state().resent.push(seq);
            }
        }
        on_control.done_waiting(waits);
    });
    ports
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
