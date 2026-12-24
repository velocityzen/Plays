//! The receiver's side of AirPlay: a TV or a speaker that senders pair
//! with and play to. It listens, pairs, encrypts, answers as a receiver
//! does, takes sound, and announces itself over mDNS. What senders do and
//! say it tells its owner, and it asks the owner what it's doing with what
//! plays: PlayCast's devices are owners, and so is the fake receiver tests
//! use.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::lock;
use network::mdns::{self, Announced, Service};
use pairing::hex::hex;
use pairing::{Accessory, Controller, Outcome, Verifying};
use plist::{Dictionary, Value};

use crate::channel::{self, Keys, Sealed};
use crate::codec::Format;
use crate::connection::Link;
use crate::credentials::TRANSIENT_PIN;
use crate::crypto;
use crate::digest;
use crate::error::{Error, Result};
use crate::message::{Message, Reader};
use crate::now_playing;
use crate::property_list;
use crate::rsa::PrivateKey;
use crate::rtp::{self, receiver};
use crate::session::{command_body, command_in, unsigned};
use crate::video::{seconds, time};

/// What a receiver is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An Apple TV, or a TV with AirPlay 2 built in: what to play comes on
    /// its remote-control stream, as tvOS has it, or with `/play`.
    Tv(Access),
    /// An AirPlay 1 TV, as an Apple TV 3: never paired with but by the code
    /// it shows, and asked for that code or its password by HTTP Digest
    /// once on each connection, before all but pairing. It takes AirPlay
    /// 2's session plain, a remote-control stream answered with nothing,
    /// and is told what to play with `/play`.
    OldTv(Access),
    /// An AirPlay 2 speaker, open to everyone: transient pairing.
    Speaker,
    /// An AirPlay 1 speaker: no pairing, unencrypted sound.
    OldSpeaker,
    /// An AirPlay 1 speaker that takes sound only encrypted, as the first
    /// AirPort Express: the key comes wrapped with the fakes' RSA key, as
    /// only a sender here sending to a fake wraps it, not the AirPort's.
    EncryptedSpeaker,
}

/// Who a TV lets play to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    /// Everyone: by transient pairing on AirPlay 2, with none on AirPlay 1.
    Open,
    /// Who gives the PIN it shows: paired once on AirPlay 2, verified after,
    /// never for a session only; on AirPlay 1, the code by HTTP Digest too.
    Pin,
    /// Who gives its password: as transient pairing's PIN on AirPlay 2, by
    /// HTTP Digest on AirPlay 1.
    Password,
}

impl Kind {
    /// Whether it speaks AirPlay 2, which takes nothing before pairing.
    fn airplay2(self) -> bool {
        matches!(self, Self::Tv(_) | Self::Speaker)
    }

    /// Whether it's an AirPlay 1 TV, which takes AirPlay 2's session.
    fn old_tv(self) -> bool {
        matches!(self, Self::OldTv(_))
    }

    /// Whether it asks by HTTP Digest for the code it shows or its password.
    fn asks_by_digest(self) -> bool {
        matches!(self, Self::OldTv(Access::Pin | Access::Password))
    }

    /// What `flags` it says, for the pairing it wants: a PIN once, a code
    /// each time, a password, or none.
    fn flags(self) -> u32 {
        match self {
            Self::Tv(Access::Pin) => 0x644,
            Self::Tv(Access::Password) => 0x4c4,
            Self::Tv(Access::Open) => 0x444,
            Self::OldTv(Access::Pin) => 0x4c,
            Self::OldTv(Access::Password) => 0xc4,
            Self::OldTv(Access::Open) => 0x44,
            Self::Speaker | Self::OldSpeaker | Self::EncryptedSpeaker => 0x4,
        }
    }
}

/// A sender paired with a receiver's PIN: its id and long-term public key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Paired {
    pub id: String,
    pub key: [u8; 32],
}

/// Who a receiver is, and who it has paired: kept, so it's the same
/// receiver to its senders after a restart.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Identity {
    /// Its id: a MAC address, as `02:11:22:33:44:55`.
    pub id: String,
    /// Its Ed25519 signing key.
    pub key: [u8; 32],
    pub paired: Vec<Paired>,
}

impl Identity {
    /// A new one: a MAC address of no one's, a key of its own, and none
    /// paired.
    pub fn new() -> Self {
        let mut mac: [u8; 6] = rand::random();
        // Set locally, and for one device alone, as no maker's is.
        mac[0] = (mac[0] | 0x02) & !0x01;
        let id = mac
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":");
        Self {
            id,
            key: rand::random(),
            paired: Vec::new(),
        }
    }
}

impl Default for Identity {
    fn default() -> Self {
        Self::new()
    }
}

/// How a receiver starts.
#[derive(Clone)]
pub struct Config {
    pub kind: Kind,
    /// Where it takes connections: one of this computer's addresses, or
    /// `0.0.0.0` for every one.
    pub address: IpAddr,
    pub identity: Identity,
    /// The PIN or code it pairs with, or its password, as its access is.
    /// An empty PIN: a new one each time a sender asks it to show one, as
    /// a TV has.
    pub secret: String,
    /// When sound comes is read off it, and how long a sender has to
    /// answer.
    pub clock: Clock,
}

/// A request it was sent.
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
        Value::from_reader(io::Cursor::new(&self.body))
            .ok()
            .and_then(Value::into_dictionary)
            .unwrap_or_default()
    }

    /// The command it carries, if it's one for the remote-control stream.
    pub fn command(&self) -> Option<Dictionary> {
        command_in(&self.body)
    }
}

/// An audio packet it took.
#[derive(Clone, Debug)]
pub struct Packet {
    pub seq: u16,
    /// Its sound's format; the sound as it was coded, decrypted; and
    /// decoded, interleaved, from -1 to 1.
    pub format: Format,
    pub frame: Vec<u8>,
    pub samples: Vec<f32>,
    /// The frames of earlier packets that came in it, coded, each with its
    /// RTP time.
    pub earlier: Vec<(u32, Vec<u8>)>,
    /// When it came, on the receiver's clock.
    pub at: Instant,
}

/// Where what's played with `/play` starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start {
    /// At this many seconds in.
    Seconds(f64),
    /// At this share of its length, as an Apple TV 3 goes by alone.
    Share(f64),
}

/// What a sender told it to do with what plays.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    /// Play `url` from `start` at `rate`, with `/play`.
    Play {
        url: String,
        start: Start,
        rate: f64,
    },
    /// Queue `url`, known as `uuid`, from `start` seconds: the first queued
    /// plays.
    Queue {
        uuid: String,
        url: String,
        start: f64,
    },
    /// Take the item `uuid` names off the queue.
    Unqueue {
        uuid: Option<String>,
    },
    Rate(f64),
    /// Go to `to` seconds in what plays, or, on the queue, in the item
    /// `uuid` names: only the one playing goes anywhere.
    Seek {
        item: Option<String>,
        to: f64,
    },
    Stop,
    /// Asked what it's doing, on the queue.
    Asked,
}

/// What a receiver heard.
#[derive(Clone, Debug)]
pub enum Heard {
    /// A connection taken, and one closed.
    Connected,
    Closed,
    /// A request, as it came, before it's answered.
    Request(Received),
    /// A sender pairing with it asked it to show `pin`.
    ShowPin(String),
    /// A sender paired with its PIN: one to keep with its identity.
    Paired(Paired),
    /// What it was told with `/play`, `/rate`, `/scrub` and `/stop`.
    Told(Told),
    /// Its volume, in dB.
    Volume(f32),
    /// Where the sender's clock is, and when it was asked the time and its
    /// answer, if it gave one.
    Clock {
        at: SocketAddr,
        answer: Option<(u64, Vec<u8>)>,
    },
    /// The sender answered what it said on the event connection: first, to
    /// it saying nothing, as receivers do at first, then to each command.
    EventAnswer {
        status: u16,
        first: bool,
    },
    /// The sender closed the event connection.
    EventsClosed,
    /// Sound at an RTP time, a sync packet (RTP time less latency, NTP
    /// time, RTP time), and the sequence number of a packet sent again.
    Sound {
        timestamp: u32,
        packet: Packet,
    },
    Sync((u32, u64, u32)),
    Resent(u16),
    /// A buffered packet dropped, as its SSRC names no format: the SSRC.
    Unnamed(u32),
    /// What plays, as a sender told it.
    Shown(Shown),
}

/// What plays, as a sender told it: by SET_PARAMETER, its title, artist
/// and album, a DMAP listing's items by tag, and its cover, each with the
/// RTP time it holds from, and how far through it is in RTP time; or by
/// POST /command, a MediaRemote message.
#[derive(Clone, PartialEq, Debug)]
pub enum Shown {
    Listing {
        items: Vec<([u8; 4], String)>,
        rtptime: Option<u32>,
    },
    Artwork {
        kind: String,
        bytes: Vec<u8>,
        rtptime: Option<u32>,
    },
    Progress {
        start: u32,
        current: u32,
        end: u32,
    },
    MediaRemote(Dictionary),
}

impl Shown {
    /// A listing's item `tag`, as text.
    pub fn item(&self, tag: &[u8; 4]) -> Option<&str> {
        let Self::Listing { items, .. } = self else {
            return None;
        };
        let (_, text) = items.iter().find(|(found, _)| found == tag)?;
        Some(text)
    }

    /// A MediaRemote message's type.
    pub fn message_type(&self) -> Option<&str> {
        let Self::MediaRemote(message) = self else {
            return None;
        };
        message.get("type")?.as_string()
    }

    /// A MediaRemote message's now playing info, and whether it takes the
    /// place of what was shown.
    pub fn now_playing_info(&self) -> Option<(&Dictionary, bool)> {
        let Self::MediaRemote(message) = self else {
            return None;
        };
        let params = message.get("params")?.as_dictionary()?;
        let replace = params.get("mergePolicy")?.as_string()? == "replace";
        Some((params.get("params")?.as_dictionary()?, replace))
    }

    /// A MediaRemote now playing info's field `name`.
    pub fn info(&self, name: &str) -> Option<&Value> {
        self.now_playing_info()?.0.get(&now_playing::key(name))
    }

    /// A MediaRemote message's playback state.
    pub fn playback_state(&self) -> Option<u64> {
        let Self::MediaRemote(message) = self else {
            return None;
        };
        let params = message.get("params")?.as_dictionary()?;
        unsigned(params.get("mrPlaybackState"))
    }
}

/// What plays, as SET_PARAMETER `request` tells it, if it does.
fn shown_by_parameter(request: &Received) -> Option<Shown> {
    let rtptime = request.header("RTP-Info").and_then(|info| {
        let (_, time) = info.split_once("rtptime=")?;
        time.split(';').next()?.trim().parse().ok()
    });
    match request.header("Content-Type")? {
        "application/x-dmap-tagged" => {
            let (_, listing) = *now_playing::items(&request.body).first()?;
            let items = now_playing::items(listing)
                .into_iter()
                .map(|(tag, value)| (tag, String::from_utf8_lossy(value).into_owned()))
                .collect();
            Some(Shown::Listing { items, rtptime })
        }
        kind if kind.starts_with("image/") => Some(Shown::Artwork {
            kind: kind.to_owned(),
            bytes: request.body.clone(),
            rtptime,
        }),
        _ => {
            let text = String::from_utf8_lossy(&request.body);
            let times = text.strip_prefix("progress:")?.trim();
            let mut times = times.split('/').map(|time| time.parse().ok());
            let (Some(start), Some(current), Some(end), None) =
                (times.next()?, times.next()?, times.next()?, times.next())
            else {
                return None;
            };
            Some(Shown::Progress {
                start,
                current,
                end,
            })
        }
    }
}

/// The MediaRemote message in `body`, if it holds one.
fn media_remote_in(body: &[u8]) -> Option<Dictionary> {
    let message = property_list::read(body)?.into_dictionary()?;
    let kind = message.get("type")?.as_string()?;
    kind.starts_with("updateMR").then_some(message)
}

/// How an answer goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    Whole,
    /// Short of its last byte, as a receiver that stops partway.
    Cut,
}

/// What a receiver's owner hears from it, and decides for it.
pub trait Owner: Send + Sync + 'static {
    /// What a sender did or said, as it comes.
    fn heard(&self, heard: Heard);

    /// What it answers `/playback-info` with: what it's doing with what
    /// plays, as `ready` makes it, empty when nothing does; or a status to
    /// refuse with.
    fn playback_info(&self) -> std::result::Result<Dictionary, u16>;

    /// A command on the remote-control stream, as it came, and what it
    /// told; and what to answer it with on the event connection: asked
    /// (`Told::Asked`), what it's doing, as `queue_info` makes it. None
    /// answers nothing.
    fn command(&self, command: Dictionary, told: Option<Told>) -> Option<Dictionary>;

    /// What it answers `GET /info` with, before pairing too, as TVs with
    /// AirPlay built in do: none says nothing.
    fn info(&self) -> Option<Dictionary> {
        None
    }

    /// Its volume, in dB.
    fn volume_db(&self) -> f32 {
        0.0
    }

    /// The delay it says it adds, in frames, on AirPlay 1.
    fn audio_latency(&self) -> u32 {
        0
    }

    /// A status to answer `request` with in place of its own answer, as a
    /// receiver busy or broken does: none.
    fn refuses(&self, _request: &Received) -> Option<u16> {
        None
    }

    /// Asked with its answer to `request` ready, before it's sent: it may
    /// wait, as a receiver answering late does, and says how it goes.
    fn deliver(&self, _request: &Received) -> Delivery {
        Delivery::Whole
    }

    /// Whether a TV takes a remote-control stream, as tvOS does. One that
    /// refuses it is told what to play with `/play`.
    fn takes_queue(&self) -> bool {
        true
    }

    /// Asked once the sender's on the event connection, before it's taken:
    /// it may wait, as a receiver slow to take it does.
    fn taking_events(&self) {}

    /// Whether SETUP gives an event connection, where the answers on the
    /// queue come.
    fn gives_events(&self) -> bool {
        true
    }
}

/// What it's doing with an item it was just given, from `start`, as
/// `/playback-info` says it.
pub fn ready(start: f64, duration: f64, rate: f64) -> Dictionary {
    let mut playback = Dictionary::new();
    playback.insert("duration".into(), duration.into());
    playback.insert("position".into(), start.into());
    playback.insert("rate".into(), rate.into());
    playback.insert("readyToPlay".into(), true.into());
    playback
}

/// Time ranges, as the queue says them, from how `/playback-info` does:
/// their starts and durations as times.
fn queue_ranges(ranges: &[Value]) -> Value {
    let ranges = ranges.iter().filter_map(Value::as_dictionary).map(|range| {
        let times = range
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), time(value.as_real()?))));
        Value::Dictionary(times.collect())
    });
    Value::Array(ranges.collect())
}

/// What it's doing, as the queue says it, from what `/playback-info`
/// would say: of the item `item`, whether it's `ready`, as tvOS says no
/// more till it is, and, still, whether it was set a rate since it was
/// ready, as tvOS says it's loading till then.
pub fn queue_info(
    item: Option<&str>,
    playback: &Dictionary,
    ready: bool,
    rated_ready: bool,
) -> Dictionary {
    let mut info = Dictionary::new();
    if let Some(uuid) = item {
        let mut item = Dictionary::new();
        item.insert("uuid".into(), uuid.into());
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
    let ready = ready
        && playback
            .get("readyToPlay")
            .and_then(Value::as_boolean)
            .unwrap_or(false);
    info.insert("readyToPlay".into(), ready.into());
    if !ready {
        return info;
    }
    for key in ["position", "duration"] {
        if let Some(seconds) = playback.get(key).and_then(Value::as_real) {
            info.insert(key.into(), time(seconds));
        }
    }
    for key in ["loadedTimeRanges", "seekableTimeRanges"] {
        if let Some(ranges) = playback.get(key).and_then(Value::as_array) {
            info.insert(key.into(), queue_ranges(ranges));
        }
    }
    let rate = playback.get("rate").and_then(Value::as_real).unwrap_or(0.0);
    info.insert("rate".into(), rate.into());
    let said = match rate {
        rate if rate > 0.0 => "playing",
        _ if rated_ready => "paused",
        _ => "loading",
    };
    let said = playback
        .get("playbackState")
        .cloned()
        .unwrap_or(said.into());
    info.insert("playbackState".into(), said);
    info
}

/// What a thread of the receiver's waits on, which is woken when it goes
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
                if let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
                    let _ = socket.send_to(&[], at);
                }
            }
        }
    }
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
                    log::debug!("airplay receiver: saying: {err}");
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
    owner: Arc<dyn Owner>,
    accessory: Mutex<Accessory>,
    /// What HTTP Digest asks for: the code shown, or the password.
    digest: Mutex<String>,
    /// Whether it shows a new PIN each time it's asked to, none given.
    new_pins: bool,
    gone: AtomicBool,
    /// Its connections, to close when it goes away, by the number each
    /// was kept as; and the next number.
    streams: Mutex<HashMap<u64, TcpStream>>,
    kept: AtomicU64,
    /// The event connection, as the session it's for goes.
    events: Mutex<EventLink>,
    /// What's said on it.
    outbox: Mutex<Option<Outbox>>,
    /// What its threads wait on, to be woken when it goes away, and told
    /// as that changes.
    waiting: Mutex<Vec<Waits>>,
    waiting_changed: Condvar,
    /// Where the sender's clock is, once a session's set up.
    sender_clock: Mutex<Option<SocketAddr>>,
    /// Where the sender takes resend requests, and the socket to ask from.
    resends: Mutex<Option<(SocketAddr, Arc<UdpSocket>)>>,
    /// How AirPlay 1's ANNOUNCE said sound comes, and how it's coded.
    announced: Mutex<(Encryption, Format)>,
}

impl Shared {
    fn heard(&self, heard: Heard) {
        self.owner.heard(heard);
    }

    /// Have a thread wait on `waits` till it goes away, woken then; at
    /// once if it's gone.
    fn wait_on(&self, waits: Waits) {
        let mut waiting = lock(&self.waiting);
        waiting.push(waits);
        self.waiting_changed.notify_all();
        if self.gone() {
            waits.wake();
        }
    }

    /// Take `waits` off what its threads wait on: once they're woken, if
    /// it's going away, so what it is isn't let go of before then.
    fn done_waiting(&self, waits: Waits) {
        lock(&self.waiting).retain(|waiting| *waiting != waits);
        self.waiting_changed.notify_all();
    }

    /// Keep a connection to close when it goes away, or close it now if
    /// it's gone: kept as the number given back, till it's let go of.
    fn keep(&self, stream: &TcpStream) -> u64 {
        let number = self.kept.fetch_add(1, Ordering::Relaxed);
        if let Ok(stream) = stream.try_clone() {
            lock(&self.streams).insert(number, stream);
        }
        if self.gone() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        number
    }

    /// Close the connection kept as `number`, which ended, and let go of
    /// it.
    fn let_go(&self, number: u64) {
        if let Some(stream) = lock(&self.streams).remove(&number) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }
}

/// An AirPlay receiver, listening till dropped.
pub struct Receiver {
    address: SocketAddr,
    shared: Arc<Shared>,
}

impl Receiver {
    /// Listen as `config` says, telling `owner` what's heard.
    pub fn start(config: Config, owner: Arc<dyn Owner>) -> io::Result<Self> {
        let listener = TcpListener::bind((config.address, 0))?;
        let address = listener.local_addr()?;
        let kind = config.kind;
        let shows_pins = matches!(kind, Kind::Tv(Access::Pin) | Kind::OldTv(Access::Pin));
        // With none given, a new PIN each time one is shown, from the start.
        let new_pins = shows_pins && config.secret.is_empty();
        let secret = match new_pins {
            true => new_pin(),
            false => config.secret.clone(),
        };
        let pin = if shows_pins { secret.as_str() } else { "" };
        let digest = match kind {
            Kind::OldTv(Access::Pin | Access::Password) | Kind::Tv(Access::Password) => {
                secret.clone()
            }
            _ => String::new(),
        };
        let identity = &config.identity;
        let paired = identity
            .paired
            .iter()
            .map(|paired| Controller {
                id: paired.id.clone(),
                key: paired.key,
            })
            .collect();
        let mut accessory = Accessory::new(
            pairing::Identity::from_secret(&identity.id, identity.key),
            paired,
        );
        accessory.keep_pin(pin);
        accessory.take_transient(match kind {
            Kind::Tv(Access::Password) => &secret,
            _ => TRANSIENT_PIN,
        });
        let shared = Arc::new(Shared {
            kind,
            clock: config.clock,
            owner,
            accessory: Mutex::new(accessory),
            digest: Mutex::new(digest),
            new_pins,
            gone: AtomicBool::new(false),
            streams: Mutex::default(),
            kept: AtomicU64::new(0),
            events: Mutex::default(),
            outbox: Mutex::default(),
            waiting: Mutex::default(),
            waiting_changed: Condvar::new(),
            sender_clock: Mutex::default(),
            resends: Mutex::default(),
            announced: Mutex::new((Encryption::None, Format::PCM)),
        });
        let accepting = Arc::clone(&shared);
        let waits = Waits::Listener(address);
        shared.wait_on(waits);
        thread::Builder::new()
            .name("airplay receiver".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if accepting.gone() {
                        break;
                    }
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let kept = accepting.keep(&stream);
                    accepting.heard(Heard::Connected);
                    let shared = Arc::clone(&accepting);
                    thread::spawn(move || {
                        serve(stream, &shared);
                        shared.let_go(kept);
                        shared.heard(Heard::Closed);
                    });
                }
                accepting.done_waiting(waits);
            })?;
        Ok(Self { address, shared })
    }

    /// Where it takes connections.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Its long-term public key, which senders verify it by.
    pub fn public_key(&self) -> [u8; 32] {
        lock(&self.shared.accessory).identity().public()
    }

    /// The senders paired with its PIN.
    pub fn paired(&self) -> Vec<Paired> {
        lock(&self.shared.accessory)
            .paired()
            .iter()
            .map(|controller| Paired {
                id: controller.id.clone(),
                key: controller.key,
            })
            .collect()
    }

    /// Forget the sender `id` paired with, which must pair again.
    pub fn forget(&self, id: &str) {
        lock(&self.shared.accessory).forget(id);
    }

    /// Ask for `code` from now on, as an AirPlay 1 TV showing another does
    /// after a while, and pair with it: the PIN it shows on AirPlay 2.
    pub fn show_code(&self, code: &str) {
        code.clone_into(&mut lock(&self.shared.digest));
        lock(&self.shared.accessory).keep_pin(code);
    }

    /// Ask for `password` from now on, as a TV whose password is changed.
    pub fn change_password(&self, password: &str) {
        password.clone_into(&mut lock(&self.shared.digest));
        if self.shared.kind == Kind::Tv(Access::Password) {
            lock(&self.shared.accessory).take_transient(password);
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

    /// Ask the sender for packets again, as a receiver missing them does.
    pub fn ask_again(&self, first: u16, count: u16) -> io::Result<()> {
        let resends = lock(&self.shared.resends).clone();
        let (to, socket) = resends.ok_or_else(|| io::Error::other("no stream set up"))?;
        socket.send_to(&receiver::resend_request(first, count), to)?;
        Ok(())
    }

    /// Whether the sender's clock answers, as it does while the session's
    /// threads run; not once nothing's there to, nor before a session.
    pub fn tells_the_time(&self) -> bool {
        let at = *lock(&self.shared.sender_clock);
        at.and_then(time_at).is_some()
    }

    /// Go off the network: every connection closed, and no more taken.
    pub fn stop(&self) {
        if self.shared.gone.swap(true, Ordering::Relaxed) {
            return;
        }
        for (_, stream) in lock(&self.shared.streams).drain() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        // Held while its threads wake, which let go of what they wait on
        // only then.
        let waiting = lock(&self.shared.waiting);
        for waits in waiting.iter() {
            waits.wake();
        }
    }

    /// Announce it over mDNS as `name`, a `model` saying `features`, as
    /// `0x4A7FDFD5,0x3C177FDE`: on `_airplay._tcp` and on `_raop._tcp`, or,
    /// an AirPlay 1 speaker, on `_raop._tcp` alone; till what's given back
    /// is dropped.
    pub fn announce(&self, name: &str, model: &str, features: &str) -> Result<Announced> {
        let services = self.services(name, model, features);
        Announced::start(&self.host(), &services).map_err(announcing)
    }

    /// As `announce`, with mDNS on `port`: a test's.
    #[cfg(test)]
    pub(crate) fn announce_on(
        &self,
        port: u16,
        name: &str,
        model: &str,
        features: &str,
    ) -> Result<Announced> {
        let services = self.services(name, model, features);
        Announced::start_on(port, &self.host(), &services).map_err(announcing)
    }

    /// The name its addresses go by: its own, as its id makes it.
    fn host(&self) -> String {
        let id = lock(&self.shared.accessory)
            .identity()
            .id()
            .replace(':', "");
        format!("airplay-{}.local.", id.to_lowercase())
    }

    /// Its records, as an Apple TV's: what it is on `_airplay._tcp`, and how
    /// it takes sound on `_raop._tcp`, which alone an AirPlay 1 speaker has.
    /// What `announce` announces, as `name`, a `model` saying `features`.
    pub fn services(&self, name: &str, model: &str, features: &str) -> Vec<Service> {
        let (id, public_key) = {
            let accessory = lock(&self.shared.accessory);
            let identity = accessory.identity();
            (identity.id().to_owned(), identity.public())
        };
        let kind = self.shared.kind;
        let flags = format!("{:#x}", kind.flags());
        let public_key = hex(&public_key);
        // What sound it takes, and how encrypted: an AirPort Express's key
        // comes wrapped with RSA.
        let (codecs, encryptions) = match kind {
            Kind::OldSpeaker => ("0,1", "0,4"),
            Kind::EncryptedSpeaker => ("0,1", "1"),
            _ => ("0,1,2,3", "0,3,5"),
        };
        let mut airplay = vec![
            ("acl", "0"),
            ("deviceid", id.as_str()),
            ("features", features),
            ("flags", flags.as_str()),
            ("model", model),
            ("pk", public_key.as_str()),
            ("protovers", "1.1"),
            ("srcvers", "770.8.1"),
        ];
        let mut raop = vec![
            ("cn", codecs),
            ("da", "true"),
            ("et", encryptions),
            ("ft", features),
            ("sf", flags.as_str()),
            ("am", model),
            ("md", "0,1,2"),
            ("pk", public_key.as_str()),
            ("tp", "UDP"),
            ("vn", "65537"),
            ("vs", "770.8.1"),
        ];
        match kind {
            Kind::OldTv(Access::Pin) => {
                airplay.push(("pin", "1"));
            }
            Kind::OldTv(Access::Password) | Kind::Tv(Access::Password) => {
                airplay.push(("pw", "1"));
                raop.push(("pw", "true"));
            }
            _ => {}
        }
        let txt = |pairs: Vec<(&str, &str)>| {
            pairs
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect()
        };
        let port = self.address.port();
        let raop = Service {
            kind: "_raop._tcp.local.".into(),
            instance: format!("{}@{name}", id.replace(':', "")),
            port,
            txt: txt(raop),
        };
        if matches!(kind, Kind::OldSpeaker | Kind::EncryptedSpeaker) {
            return vec![raop];
        }
        let airplay = Service {
            kind: "_airplay._tcp.local.".into(),
            instance: name.into(),
            port,
            txt: txt(airplay),
        };
        vec![airplay, raop]
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Why announcing failed, as this crate says it.
fn announcing(err: mdns::Error) -> Error {
    match err {
        mdns::Error::Mdns(err) => Error::protocol(err.to_string()),
        mdns::Error::Io(err) => Error::Io(err),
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

/// Where a connection is: this end's address, which what it sets up
/// listens at, and the sender's, where its clock and resend requests are.
#[derive(Clone, Copy)]
struct Ends {
    here: IpAddr,
    sender: IpAddr,
}

/// One connection: requests in, answers out, encrypted once paired.
fn serve(stream: TcpStream, shared: &Arc<Shared>) {
    let (Ok(here), Ok(sender)) = (stream.local_addr(), stream.peer_addr()) else {
        return;
    };
    let ends = Ends {
        here: here.ip(),
        sender: sender.ip(),
    };
    let mut link = Link::timed_by(stream, shared.clock.clone());
    let mut reader = Reader::default();
    // The session's secret, for the event connection's keys.
    let mut secret: Option<Vec<u8>> = None;
    // What a TV that asks by HTTP Digest asks with, and whether it was
    // given what it asks for.
    let nonce = pairing::hex::uuid();
    // Pair-verify under way on this connection.
    let mut verifying = Verifying::default();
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
        shared.heard(Heard::Request(received.clone()));
        let reply = if asks_by_digest(shared, &received, &nonce, &mut let_in) {
            Reply::status(401).header(
                "WWW-Authenticate",
                format!("Digest realm=\"airplay\", nonce=\"{nonce}\""),
            )
        } else {
            answer(shared, &received, secret.as_deref(), ends, &mut verifying)
        };
        let cut = shared.owner.deliver(&received) == Delivery::Cut;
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
            link = Link::Sealed(Sealed::new(stream, channel::control(&paired).swapped()));
            secret = Some(paired);
        }
    }
}

/// Whether `request` is to be answered 401, asking by HTTP Digest for the
/// code it shows or its password: by a TV that asks for it, on a connection
/// not let in yet, for all but pairing. Given it, with `nonce`, the
/// connection is let in.
fn asks_by_digest(shared: &Shared, request: &Received, nonce: &str, let_in: &mut bool) -> bool {
    if *let_in || !shared.kind.asks_by_digest() || request.path().starts_with("/pair-") {
        return false;
    }
    let code = lock(&shared.digest).clone();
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

fn answer(
    shared: &Arc<Shared>,
    request: &Received,
    secret: Option<&[u8]>,
    ends: Ends,
    verifying: &mut Verifying,
) -> Reply {
    let kind = shared.kind;
    let before_pairing = matches!(
        (request.method.as_str(), request.path()),
        ("POST", "/pair-pin-start" | "/pair-setup" | "/pair-verify") | ("GET", "/info")
    );
    // An AirPlay 2 receiver takes nothing else until paired.
    if !before_pairing && !request.sealed && kind.airplay2() {
        return Reply::status(403);
    }
    if let Some(status) = shared.owner.refuses(request) {
        return Reply::status(status);
    }
    match (request.method.as_str(), request.path()) {
        ("POST", "/pair-pin-start") => {
            show_pin(shared);
            Reply::ok()
        }
        ("POST", "/pair-setup") => {
            let transient = request.header("X-Apple-HKP") == Some("4");
            if transient && kind == Kind::Tv(Access::Pin) {
                // A TV that wants its PIN doesn't pair for a session only.
                return Reply::status(470);
            }
            pair_setup(shared, request)
        }
        ("POST", "/pair-verify") => {
            pairing(lock(&shared.accessory).verify(verifying, &request.body))
        }
        ("GET", "/info") => match shared.owner.info() {
            Some(info) => Reply::ok().plist(info),
            None => Reply::status(404),
        },
        ("ANNOUNCE", _) => announce(shared, request),
        ("SETUP", _) if request.header("Transport").is_some() => setup_v1(shared, request, ends),
        ("SETUP", _) => setup(shared, request, secret, ends),
        ("SET_PARAMETER", _) => {
            let text = String::from_utf8_lossy(&request.body);
            if let Some(db) = text
                .strip_prefix("volume:")
                .and_then(|db| db.trim().parse().ok())
            {
                shared.heard(Heard::Volume(db));
            } else if let Some(shown) = shown_by_parameter(request) {
                shared.heard(Heard::Shown(shown));
            }
            Reply::ok()
        }
        ("POST", "/command") if let Some(message) = media_remote_in(&request.body) => {
            shared.heard(Heard::Shown(Shown::MediaRemote(message)));
            Reply::ok()
        }
        ("GET_PARAMETER", _) => {
            let db = shared.owner.volume_db();
            Reply::ok().body(
                "text/parameters",
                format!("volume: {db:.6}\r\n").into_bytes(),
            )
        }
        ("POST", "/play" | "/rate" | "/scrub" | "/stop") | ("GET", "/playback-info") => {
            told(shared, request)
        }
        ("POST", "/command") => command(shared, request),
        ("RECORD" | "FLUSH" | "TEARDOWN" | "OPTIONS", _)
        | ("SETRATEANCHORTIME" | "FLUSHBUFFERED" | "SETPEERS" | "SETPEERSX", _)
        | ("PUT", "/setProperty")
        | ("POST", "/feedback") => Reply::ok(),
        _ => Reply::status(404),
    }
}

/// The answer to a pairing message, and the secret it leads to.
fn pairing(result: pairing::Result<(Vec<u8>, Outcome)>) -> Reply {
    match result {
        Ok((body, outcome)) => {
            let mut reply = Reply::ok().body("application/octet-stream", body);
            if let Outcome::Secret { secret, .. } = outcome {
                reply.secret = Some(secret);
            }
            reply
        }
        Err(_) => Reply::status(470),
    }
}

/// A PIN of four digits, as a TV shows.
fn new_pin() -> String {
    format!("{:04}", rand::random_range(0..10_000))
}

/// Show a PIN, as a sender pairing asks: a new one, for a TV that shows
/// one each time, which an AirPlay 1 TV asks for by HTTP Digest too.
fn show_pin(shared: &Shared) {
    let mut accessory = lock(&shared.accessory);
    if shared.new_pins {
        let pin = new_pin();
        accessory.keep_pin(&pin);
        if shared.kind.asks_by_digest() {
            pin.clone_into(&mut lock(&shared.digest));
        }
    }
    let pin = accessory.pin().unwrap_or_default().to_owned();
    drop(accessory);
    shared.heard(Heard::ShowPin(pin));
}

/// A pair-setup message answered, and a sender that paired with it told
/// of, to keep.
fn pair_setup(shared: &Shared, request: &Received) -> Reply {
    let result = lock(&shared.accessory).setup(&request.body);
    if let Ok((_, Outcome::Paired(Controller { id, key }))) = &result {
        shared.heard(Heard::Paired(Paired {
            id: id.clone(),
            key: *key,
        }));
    }
    pairing(result)
}

/// AirPlay 1's ANNOUNCE: the stream, coded as its `rtpmap` and `fmtp`
/// say, and the key its sound is encrypted with if it is, wrapped with the
/// fakes' key. A codec it doesn't know is refused, and so, by one that
/// takes sound only encrypted, a stream without the key.
fn announce(shared: &Shared, request: &Received) -> Reply {
    let sdp = String::from_utf8_lossy(&request.body);
    let attribute = |name: &str| {
        sdp.lines().find_map(|line| {
            let value = line.strip_prefix("a=")?.strip_prefix(name)?;
            Some(value.strip_prefix(':')?.trim().to_owned())
        })
    };
    let Some(format) = Format::from_sdp(&sdp) else {
        return Reply::status(415);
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
    *lock(&shared.announced) = (announced, format);
    Reply::ok()
}

/// AirPlay 1's SETUP: the sender's ports in the Transport header, ours in
/// the answer's.
fn setup_v1(shared: &Arc<Shared>, request: &Received, ends: Ends) -> Reply {
    let transport = request.header("Transport").unwrap_or_default();
    let resends = transport
        .split(';')
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| *name == "control_port")
        .and_then(|(_, port)| port.parse::<u16>().ok());
    let (encryption, format) = *lock(&shared.announced);
    let Ok((data, control)) = take_sound(shared, encryption, format, resends, ends) else {
        return Reply::status(500);
    };
    let latency = shared.owner.audio_latency();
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

/// Buffered sound's stream type, and the bytes of it said to be held, as a
/// HomePod says.
const BUFFERED: u64 = 103;
const BUFFER_SIZE: u64 = 8 * 1024 * 1024;

/// AirPlay 2's SETUP: first the session's, which has it ask the sender's
/// clock and gives an event connection; then the stream's: the queue's, or
/// the ports sound goes to.
fn setup(shared: &Arc<Shared>, request: &Received, secret: Option<&[u8]>, ends: Ends) -> Reply {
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
        return setup_queue(shared);
    }
    if let Some(stream) = stream {
        let key = stream
            .get("shk")
            .and_then(Value::as_data)
            .and_then(|key| <[u8; 32]>::try_from(key).ok());
        let encryption = key.map_or(Encryption::None, Encryption::Sealed);
        // Its `audioFormat`, of the codec of its `ct`; or, without it, its
        // `ct` at 44.1 kHz: PCM without either.
        let ct = unsigned(stream.get("ct"));
        let format = match unsigned(stream.get("audioFormat")) {
            Some(bit) => Format::from_audio_format(bit)
                .filter(|format| ct.is_none_or(|ct| format.compression_type() == ct)),
            None => ct.map_or(Some(Format::PCM), Format::from_compression_type),
        };
        let Some(format) = format else {
            return Reply::status(415);
        };
        if unsigned(stream.get("type")) == Some(BUFFERED) {
            let Ok(data) = take_buffered(shared, encryption, ends) else {
                return Reply::status(500);
            };
            let mut answer = Dictionary::new();
            answer.insert("type".into(), int(BUFFERED));
            answer.insert("dataPort".into(), int(data.into()));
            answer.insert("audioBufferSize".into(), int(BUFFER_SIZE));
            return streams(answer);
        }
        let resends = port(stream, "controlPort");
        let Ok((data, control)) = take_sound(shared, encryption, format, resends, ends) else {
            return Reply::status(500);
        };
        let mut answer = Dictionary::new();
        answer.insert("type".into(), int(0x60));
        answer.insert("dataPort".into(), int(data.into()));
        answer.insert("controlPort".into(), int(control.into()));
        return streams(answer);
    }
    if let Some(port) = port(&body, "timingPort") {
        ask_the_time(shared, SocketAddr::new(ends.sender, port));
    }
    let mut answer = Dictionary::new();
    // Encrypted once paired; the AirPlay 1 TV's plain, as it doesn't pair.
    let keys = match (secret, shared.kind) {
        (Some(secret), _) => Some(Some(channel::events(secret).swapped())),
        (None, kind) if kind.old_tv() => Some(None),
        (None, _) => None,
    };
    if let Some(keys) = keys
        && shared.owner.gives_events()
        && let Ok(port) = talk_back(shared, keys, ends)
    {
        answer.insert("eventPort".into(), int(port.into()));
    }
    answer.insert("timingPort".into(), int(0));
    Reply::ok().plist(answer)
}

/// SETUP of the remote-control stream: taken by a TV that takes it, with
/// an id; by an AirPlay 1 TV, with none; refused by others.
fn setup_queue(shared: &Shared) -> Reply {
    if shared.kind.old_tv() {
        return Reply::ok().plist(Dictionary::new());
    }
    if !matches!(shared.kind, Kind::Tv(_)) || !shared.owner.takes_queue() {
        return Reply::status(400);
    }
    let mut answer = Dictionary::new();
    answer.insert("type".into(), int(130));
    answer.insert("streamID".into(), int(1));
    streams(answer)
}

/// SETUP's answer of one stream.
fn streams(stream: Dictionary) -> Reply {
    let mut streams = Dictionary::new();
    streams.insert(
        "streams".into(),
        Value::Array(vec![Value::Dictionary(stream)]),
    );
    Reply::ok().plist(streams)
}

/// What a TV is told without the queue: what to play with `/play`, driven
/// with `/rate`, `/scrub` and `/stop`, and asked what it's doing with
/// `/playback-info`.
fn told(shared: &Shared, request: &Received) -> Reply {
    let told = match (request.method.as_str(), request.path()) {
        ("POST", "/play") => {
            let body = request.dictionary();
            let url = body.get("Content-Location").and_then(Value::as_string);
            let real = |key: &str| body.get(key).and_then(Value::as_real);
            // An Apple TV 3 goes by the share of the length alone, and
            // starts at the start without it.
            let start = if shared.kind.old_tv() {
                Start::Share(real("Start-Position").unwrap_or(0.0))
            } else {
                Start::Seconds(real("Start-Position-Seconds").unwrap_or(0.0))
            };
            Told::Play {
                url: url.unwrap_or_default().to_owned(),
                start,
                rate: real("rate").unwrap_or(1.0),
            }
        }
        ("POST", "/rate") => Told::Rate(request.query("value").unwrap_or(0.0)),
        ("POST", "/scrub") => Told::Seek {
            item: None,
            to: request.query("position").unwrap_or(0.0),
        },
        ("POST", "/stop") => Told::Stop,
        ("GET", "/playback-info") => {
            return match shared.owner.playback_info() {
                Ok(playback) => Reply::ok().plist(playback),
                Err(status) => Reply::status(status),
            };
        }
        _ => return Reply::status(404),
    };
    shared.heard(Heard::Told(told));
    Reply::ok()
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
    let told = match string(command.get("type")).unwrap_or_default().as_str() {
        "insertPlayQueueItem" => {
            let item = command.get("item").and_then(Value::as_dictionary);
            let field = |key: &str| item.and_then(|item| item.get(key));
            Some(Told::Queue {
                uuid: string(field("uuid")).unwrap_or_default(),
                url: string(field("Content-Location")).unwrap_or_default(),
                start: seconds(field("Start-Position")).unwrap_or(0.0),
            })
        }
        "removePlayQueueItem" => Some(Told::Unqueue {
            uuid: named("item"),
        }),
        "setRate" => Some(Told::Rate(
            command.get("rate").and_then(Value::as_real).unwrap_or(0.0),
        )),
        "seek" => seconds(command.get("time")).map(|to| Told::Seek {
            item: named("item"),
            to,
        }),
        "playbackInfo" => Some(Told::Asked),
        _ => None,
    };
    let id = command.get("messageID").cloned();
    if let Some(info) = shared.owner.command(command, told) {
        let mut answer = Dictionary::new();
        answer.insert("type".into(), "playbackInfo".into());
        answer.insert("kind".into(), "response".into());
        if let Some(id) = id {
            answer.insert("messageID".into(), id);
        }
        answer.insert("info".into(), Value::Dictionary(info));
        if let Some(outbox) = lock(&shared.outbox).as_mut() {
            outbox.say(answer);
        }
    }
    Reply::ok()
}

/// Ask the sender's clock at `at` the time, and tell what it answered.
fn ask_the_time(shared: &Shared, at: SocketAddr) {
    *lock(&shared.sender_clock) = Some(at);
    let answer = time_at(at);
    shared.heard(Heard::Clock { at, answer });
}

/// How long the sender's clock has to answer, on another computer: here,
/// one that isn't there refuses the question at once.
const CLOCK_ANSWERS_IN: Duration = Duration::from_secs(2);

/// When the clock at `to` was asked the time, and its answer; none if
/// nothing's there to answer.
fn time_at(to: SocketAddr) -> Option<(u64, Vec<u8>)> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Connected, a port nothing's at refuses the question, not leaves it.
    socket.connect(to).ok()?;
    socket.set_read_timeout(Some(CLOCK_ANSWERS_IN)).ok()?;
    let sent = rtp::ntp_now();
    socket.send(&receiver::timing_request(1, sent)).ok()?;
    let mut answer = [0; 64];
    let n = socket.recv(&mut answer).ok()?;
    Some((sent, answer[..n].to_vec()))
}

/// Listen for the event connection, encrypted with `keys` or plain; once
/// the sender's on it, say something, then what it's given to, telling the
/// status of the sender's answers, until either side closes it.
fn talk_back(shared: &Arc<Shared>, keys: Option<Keys>, ends: Ends) -> io::Result<u16> {
    let listener = TcpListener::bind((ends.here, 0))?;
    let at = listener.local_addr()?;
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
        shared.owner.taking_events();
        if shared.gone() {
            return;
        }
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
        let kept = shared.keep(&stream);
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
                    log::debug!("airplay receiver: saying: {err}");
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
        let mut first = true;
        while let Ok(Some(answer)) = reader.read(&mut reading) {
            shared.heard(Heard::EventAnswer {
                status: answer.status(),
                first,
            });
            first = false;
        }
        shared.let_go(kept);
        shared.heard(Heard::EventsClosed);
    });
    Ok(at.port())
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

/// An audio packet that came `at` this time, its RTP time first: its sound
/// decrypted, as coded, and decoded as `format`; and the earlier frames
/// that came in it.
fn open(
    packet: &[u8],
    encryption: &Encryption,
    format: Format,
    at: Instant,
) -> Option<(u32, Packet)> {
    let (seq, timestamp) = receiver::audio(packet)?;
    let (clear, blocks) = receiver::redundant(packet)?;
    let payload = opened(packet, clear, encryption)?;
    let mut frame = &payload[..];
    let mut earlier = Vec::new();
    for (back, length) in blocks {
        let (block, after) = frame.split_at_checked(length)?;
        earlier.push((timestamp.wrapping_sub(back), block.to_vec()));
        frame = after;
    }
    let samples = format.decode(frame)?;
    let packet = Packet {
        seq,
        format,
        frame: frame.to_vec(),
        samples,
        earlier,
        at,
    };
    Some((timestamp, packet))
}

/// A buffered packet, as `open` gives a realtime one: with its sequence
/// number's low 16 bits. It's decoded in the format its SSRC names, as
/// Shairport Sync decodes it, whatever the SETUP said; none where its SSRC
/// names none.
fn open_buffered(packet: &[u8], encryption: &Encryption, at: Instant) -> Option<(u32, Packet)> {
    let (seq, timestamp, ssrc) = receiver::buffered(packet)?;
    let format = Format::from_buffered_ssrc(ssrc)?;
    let frame = opened(packet, 0, encryption)?;
    let samples = format.decode(&frame)?;
    let packet = Packet {
        seq: seq as u16,
        format,
        frame,
        samples,
        earlier: Vec::new(),
        at,
    };
    Some((timestamp, packet))
}

/// What a packet carries after its header and `clear` bytes in the clear,
/// decrypted.
fn opened(packet: &[u8], clear: usize, encryption: &Encryption) -> Option<Vec<u8>> {
    let payload = packet.get(12 + clear..)?;
    Some(match encryption {
        Encryption::Sealed(key) => {
            // What's sealed, and the nonce's eight bytes.
            let (sealed, nonce) = payload.split_last_chunk::<8>()?;
            pairing::crypto::open(key, *nonce, &packet[4..12], sealed).ok()?
        }
        Encryption::Aes { key, iv } => {
            let mut payload = payload.to_vec();
            crypto::cbc_decrypt(key, iv, &mut payload);
            payload
        }
        Encryption::None => payload.to_vec(),
    })
}

/// Take sound, in `format`, on a data port and a control port, which
/// it gives; `resends` is the port where the sender takes requests to send
/// packets again.
fn take_sound(
    shared: &Arc<Shared>,
    encryption: Encryption,
    format: Format,
    resends: Option<u16>,
    ends: Ends,
) -> io::Result<(u16, u16)> {
    let data = UdpSocket::bind((ends.here, 0))?;
    let control = Arc::new(UdpSocket::bind((ends.here, 0))?);
    let (data_at, control_at) = (data.local_addr()?, control.local_addr()?);
    if let Some(port) = resends {
        *lock(&shared.resends) = Some((SocketAddr::new(ends.sender, port), Arc::clone(&control)));
    }
    let on_data = Arc::clone(shared);
    let waits = Waits::Socket(data_at);
    shared.wait_on(waits);
    thread::spawn(move || {
        // Room for a packet of 24-bit stereo, which is past a usual MTU.
        let mut buffer = [0; 4096];
        while let Ok(n) = data.recv(&mut buffer) {
            if on_data.gone() {
                break;
            }
            let at = on_data.clock.now();
            if let Some((timestamp, packet)) = open(&buffer[..n], &encryption, format, at) {
                on_data.heard(Heard::Sound { timestamp, packet });
            }
        }
        on_data.done_waiting(waits);
    });
    let on_control = Arc::clone(shared);
    let waits = Waits::Socket(control_at);
    shared.wait_on(waits);
    thread::spawn(move || {
        // Room for a packet of 24-bit stereo, which is past a usual MTU.
        let mut buffer = [0; 4096];
        while let Ok(n) = control.recv(&mut buffer) {
            if on_control.gone() {
                break;
            }
            let packet = &buffer[..n];
            if let Some(sync) = receiver::sync(packet) {
                on_control.heard(Heard::Sync(sync));
            } else if let Some(original) = receiver::resent(packet)
                && let at = on_control.clock.now()
                && let Some((_, packet)) = open(original, &encryption, format, at)
            {
                on_control.heard(Heard::Resent(packet.seq));
            }
        }
        on_control.done_waiting(waits);
    });
    Ok((data_at.port(), control_at.port()))
}

/// Take buffered sound on a TCP port, which it gives: one connection,
/// each packet after its length, in the format its SSRC names.
fn take_buffered(shared: &Arc<Shared>, encryption: Encryption, ends: Ends) -> io::Result<u16> {
    let listener = TcpListener::bind((ends.here, 0))?;
    let at = listener.local_addr()?;
    let on_data = Arc::clone(shared);
    let waits = Waits::Listener(at);
    shared.wait_on(waits);
    thread::spawn(move || {
        let accepted = listener.accept();
        on_data.done_waiting(waits);
        let Ok((mut stream, _)) = accepted else {
            return;
        };
        let number = on_data.keep(&stream);
        while let Some(packet) = framed(&mut stream) {
            if on_data.gone() {
                break;
            }
            if let Some((_, _, ssrc)) = receiver::buffered(&packet)
                && Format::from_buffered_ssrc(ssrc).is_none()
            {
                on_data.heard(Heard::Unnamed(ssrc));
                continue;
            }
            let at = on_data.clock.now();
            if let Some((timestamp, packet)) = open_buffered(&packet, &encryption, at) {
                on_data.heard(Heard::Sound { timestamp, packet });
            }
        }
        on_data.let_go(number);
    });
    Ok(at.port())
}

/// The next of buffered sound's packets: after its length in two bytes,
/// which count themselves.
fn framed(stream: &mut impl Read) -> Option<Vec<u8>> {
    let mut length = [0; 2];
    stream.read_exact(&mut length).ok()?;
    let length = usize::from(u16::from_be_bytes(length)).checked_sub(length.len())?;
    let mut packet = vec![0; length];
    stream.read_exact(&mut packet).ok()?;
    Some(packet)
}

#[cfg(test)]
#[path = "tests/receiver.rs"]
mod tests;
