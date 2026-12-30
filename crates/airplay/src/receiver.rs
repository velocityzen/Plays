//! A TV or speaker that other devices play to.
//!
//! A [`Receiver`] accepts connections, pairs, decrypts, decodes the sound, and
//! announces itself with mDNS. It does not play media itself. Your
//! implementation of [`Owner`] gets everything that senders do, and reports
//! what plays.
//!
//! The receiver has one session at a time. A sender that sets up a session
//! takes over from the sender before it, whose connections the receiver
//! closes.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::lock;
use network::mdns::{Announced, Service};
use pairing::hex::hex;
use pairing::{Accessory, Controller, Outcome, Verifying};
use plist::{Dictionary, Value};

use crate::channel::{self, Keys, Sealed};
use crate::codec::Format;
use crate::connection::Link;
use crate::credentials::TRANSIENT_PIN;
use crate::crypto;
use crate::digest;
use crate::error::Result;
use crate::message::{Message, Reader};
use crate::now_playing;
use crate::property_list;
use crate::rsa::PrivateKey;
use crate::rtp::{self, receiver};
use crate::session::{command_body, command_in, unsigned};
use crate::video::{seconds, time};

/// The kind of receiver.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An Apple TV, or a TV with AirPlay 2. It gets the media on a
    /// remote-control stream or with `/play`.
    Tv(Access),
    /// An AirPlay 1 TV, such as an Apple TV 3.
    ///
    /// It gets the media with `/play`. It asks for its code or its password
    /// with HTTP Digest, once on each connection. It accepts a session of
    /// AirPlay 2 without encryption, but does not answer on a remote-control
    /// stream.
    OldTv(Access),
    /// An AirPlay 2 speaker that is open to everyone.
    Speaker,
    /// An AirPlay 1 speaker without pairing and without encryption.
    OldSpeaker,
    /// An AirPlay 1 speaker that accepts only encrypted sound, such as the
    /// first AirPort Express.
    ///
    /// It uses a test key and not the key of the AirPort, so only this crate
    /// can send sound to it.
    EncryptedSpeaker,
}

/// The rule for who can play to a TV.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    /// Everyone.
    Open,
    /// Senders that give the PIN that the TV shows. With AirPlay 2, this is
    /// necessary once. With AirPlay 1, the TV also asks for it on each
    /// connection.
    Pin,
    /// Senders that give the password.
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

/// A sender that paired with the PIN of a receiver.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Paired {
    /// The id of the sender.
    pub id: String,
    /// The long-term public key of the sender.
    pub key: [u8; 32],
}

/// The identity of a receiver, and the senders that paired with it.
///
/// Store it, so that senders recognize the receiver after a restart.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Identity {
    /// The id, which has the form of a MAC address, such as
    /// `02:11:22:33:44:55`.
    pub id: String,
    /// The Ed25519 signing key. Keep it secret.
    pub key: [u8; 32],
    /// The senders that paired with the receiver.
    pub paired: Vec<Paired>,
}

impl Identity {
    /// Creates an identity with a random id and a new key, and without paired
    /// senders.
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

/// The configuration of a receiver.
#[derive(Clone)]
pub struct Config {
    /// The kind of receiver.
    pub kind: Kind,
    /// The address to accept connections at. Use `0.0.0.0` for all addresses
    /// of this computer.
    pub address: IpAddr,
    /// The identity of the receiver.
    pub identity: Identity,
    /// The PIN, the code or the password, depending on [`Access`]. If it is
    /// empty and the receiver uses a PIN, the receiver chooses a new PIN each
    /// time.
    pub secret: String,
    /// The clock that measures the arrival time of the sound, and the time
    /// that a sender has to answer.
    pub clock: Clock,
}

/// A request from a sender.
#[derive(Clone, Debug)]
pub struct Received {
    /// The method, such as `POST`.
    pub method: String,
    /// The URI with its query.
    pub uri: String,
    /// The names and values of the headers.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
    /// Whether the request was encrypted.
    pub sealed: bool,
}

impl Received {
    /// Returns the value of the header `name`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Returns the URI without its query.
    pub fn path(&self) -> &str {
        self.uri.split('?').next().unwrap_or_default()
    }

    /// Returns the number with the name `key` in the query, if there is one.
    pub fn query(&self, key: &str) -> Option<f64> {
        let (_, query) = self.uri.split_once('?')?;
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| value.parse().ok())
    }

    /// Returns the body as a dictionary. The result is empty if the body is
    /// not a property list with a dictionary.
    pub fn dictionary(&self) -> Dictionary {
        Value::from_reader(io::Cursor::new(&self.body))
            .ok()
            .and_then(Value::into_dictionary)
            .unwrap_or_default()
    }

    /// Returns the command for the remote-control stream, if the request
    /// contains one.
    pub fn command(&self) -> Option<Dictionary> {
        command_in(&self.body)
    }
}

/// A packet of sound.
#[derive(Clone, Debug)]
pub struct Packet {
    /// The sequence number.
    pub seq: u16,
    /// The format of the sound.
    pub format: Format,
    /// The encoded sound after decryption.
    pub frame: Vec<u8>,
    /// The decoded samples, interleaved, from -1.0 to 1.0.
    pub samples: Vec<f32>,
    /// The encoded frames of earlier packets that this packet also contains,
    /// each with its RTP time.
    pub earlier: Vec<(u32, Vec<u8>)>,
    /// The arrival time, on the clock of the receiver.
    pub at: Instant,
}

/// The start position of media from `/play`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start {
    /// A position in seconds.
    Seconds(f64),
    /// A fraction of the duration, from 0.0 to 1.0. An Apple TV 3 uses only
    /// this form.
    Share(f64),
}

/// A playback command from a sender.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    /// Play media. This comes from `/play`.
    Play {
        /// The address of the media.
        url: String,
        /// The start position.
        start: Start,
        /// The playback rate. 0.0 means paused.
        rate: f64,
    },
    /// Add media to the queue. The first media in the queue plays.
    Queue {
        /// The id of the media in the queue.
        uuid: String,
        /// The address of the media.
        url: String,
        /// The start position, in seconds.
        start: f64,
    },
    /// Remove media from the queue.
    Unqueue {
        /// The id of the media.
        uuid: Option<String>,
    },
    /// Change the playback rate. 0.0 means paused.
    Rate(f64),
    /// Move to another position.
    Seek {
        /// The id of the media in the queue. If this is not the media that
        /// plays, ignore the command.
        item: Option<String>,
        /// The new position, in seconds.
        to: f64,
    },
    /// Stop playback.
    Stop,
    /// Report the playback status. This comes from the queue.
    Asked,
}

/// Something that a receiver reports to its [`Owner`].
#[derive(Clone, Debug)]
pub enum Heard {
    /// A sender opened a control connection.
    Connected,
    /// A sender closed a control connection.
    Closed,
    /// A request arrived. The receiver has not answered it yet.
    Request(Received),
    /// A sender wants to pair. Show this PIN to the user.
    ShowPin(String),
    /// A sender paired with the PIN. Store it with the [`Identity`].
    Paired(Paired),
    /// A playback command from `/play`, `/rate`, `/scrub` or `/stop`.
    Told(Told),
    /// A new volume, in decibels.
    Volume(f32),
    /// The result of a request for the time of the sender.
    Clock {
        /// The address of the clock of the sender.
        at: SocketAddr,
        /// The time of the request and the bytes of the answer, or `None` if
        /// there was no answer.
        answer: Option<(u64, Vec<u8>)>,
    },
    /// The sender answered a message on the event connection.
    EventAnswer {
        /// The status code of the answer.
        status: u16,
        /// Whether this is the answer to the empty message that a receiver
        /// sends first.
        first: bool,
    },
    /// The sender closed the event connection.
    EventsClosed,
    /// A sender set up a session in place of the session before, which is
    /// over. Nothing that the previous sender gave plays any more.
    ///
    /// This comes after the [`Request`](Self::Request) that sets up the new
    /// session, and before anything else from its sender.
    Replaced,
    /// A packet of sound arrived.
    Sound {
        /// The RTP time of the packet.
        timestamp: u32,
        /// The packet.
        packet: Packet,
    },
    /// A sync packet arrived. It contains the RTP time without the latency,
    /// the NTP time, and the RTP time.
    Sync((u32, u64, u32)),
    /// The sender sent a packet again. Contains the sequence number.
    Resent(u16),
    /// The receiver dropped a buffered packet, because its SSRC does not name
    /// a format. Contains the SSRC.
    Unnamed(u32),
    /// The sender sent information about the current media.
    Shown(Shown),
}

/// The information about the current media that a sender sent.
///
/// `MediaRemote` comes from `POST /command`, and the other variants come from
/// SET_PARAMETER.
#[derive(Clone, PartialEq, Debug)]
pub enum Shown {
    /// The title, artist and album, as a DMAP listing.
    Listing {
        /// The four-letter tag and the text of each item.
        items: Vec<([u8; 4], String)>,
        /// The RTP time from which the listing is valid.
        rtptime: Option<u32>,
    },
    /// The cover.
    Artwork {
        /// The MIME type.
        kind: String,
        /// The contents of the image file.
        bytes: Vec<u8>,
        /// The RTP time from which the cover is valid.
        rtptime: Option<u32>,
    },
    /// The progress, in RTP time.
    Progress {
        /// The start of the media.
        start: u32,
        /// The current position.
        current: u32,
        /// The end of the media.
        end: u32,
    },
    /// All information in one message, in the format of the MediaRemote
    /// framework from Apple.
    MediaRemote(Dictionary),
}

impl Shown {
    /// Returns the text of the item `tag` in a listing.
    pub fn item(&self, tag: &[u8; 4]) -> Option<&str> {
        let Self::Listing { items, .. } = self else {
            return None;
        };
        let (_, text) = items.iter().find(|(found, _)| found == tag)?;
        Some(text)
    }

    /// Returns the media information in a MediaRemote message, and whether it
    /// replaces all earlier information. If it does not, it only changes some
    /// fields.
    pub fn now_playing_info(&self) -> Option<(&Dictionary, bool)> {
        let Self::MediaRemote(message) = self else {
            return None;
        };
        let params = message.get("params")?.as_dictionary()?;
        let replace = params.get("mergePolicy")?.as_string()? == "replace";
        Some((params.get("params")?.as_dictionary()?, replace))
    }

    /// Returns the field `name` of the media information in a MediaRemote
    /// message.
    pub fn info(&self, name: &str) -> Option<&Value> {
        self.now_playing_info()?.0.get(&now_playing::key(name))
    }

    /// Returns the playback state in a MediaRemote message.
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

/// How to send an answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    /// The complete answer.
    Whole,
    /// The answer without its last byte. A test uses this to imitate a broken
    /// connection.
    Cut,
}

/// Reacts to senders, and reports what plays.
///
/// The receiver calls these methods on its own threads. Only the first three
/// methods are required. The others have defaults for a normal receiver.
pub trait Owner: Send + Sync + 'static {
    /// Gets a report about something that a sender did.
    fn heard(&self, heard: Heard);

    /// Returns the playback status for `/playback-info`.
    ///
    /// [`ready`] creates a suitable dictionary. Return an empty one if nothing
    /// plays.
    ///
    /// # Errors
    ///
    /// Returns the HTTP status code to send if the receiver refuses to answer.
    fn playback_info(&self) -> std::result::Result<Dictionary, u16>;

    /// Carries out a command from the remote-control stream.
    ///
    /// `command` is the command as the sender sent it. `told` is its meaning,
    /// if this crate knows it. The receiver sends the returned dictionary on
    /// the event connection. For [`Told::Asked`], return the playback status
    /// from [`queue_info`]. `None` sends no answer.
    fn command(&self, command: Dictionary, told: Option<Told>) -> Option<Dictionary>;

    /// Returns the answer to `GET /info`, which a sender can request before
    /// pairing. The default is `None`, which sends the status 404.
    fn info(&self) -> Option<Dictionary> {
        None
    }

    /// Returns the volume in decibels.
    fn volume_db(&self) -> f32 {
        0.0
    }

    /// Returns the delay that an AirPlay 1 receiver reports, in frames.
    fn audio_latency(&self) -> u32 {
        0
    }

    /// Returns an HTTP status code to refuse a request with. The default is
    /// `None`, which answers the request normally.
    fn refuses(&self, _request: &Received) -> Option<u16> {
        None
    }

    /// Runs before an answer is sent, and chooses how to send it. The answer
    /// waits until this method returns.
    fn deliver(&self, _request: &Received) -> Delivery {
        Delivery::Whole
    }

    /// Returns `true` if a TV accepts a remote-control stream. If not, senders
    /// use `/play`.
    fn takes_queue(&self) -> bool {
        true
    }

    /// Runs after a sender opened the event connection, and before the
    /// receiver accepts it. The connection waits until this method returns.
    fn taking_events(&self) {}

    /// Returns `true` if SETUP gives an event connection. The answers to
    /// commands from the queue use this connection.
    fn gives_events(&self) -> bool {
        true
    }
}

/// Creates the playback status of media that just started, in the format of
/// `/playback-info`.
///
/// `start` and `duration` are in seconds. A `rate` of 0.0 means paused.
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

/// Converts a playback status from the format of `/playback-info` into the
/// format of the queue.
///
/// - `item` is the id of the media in the queue.
/// - `ready` tells whether the media is ready. If not, the result contains
///   only this fact.
/// - `rated_ready` tells whether the sender set a rate after the media was
///   ready. If not, paused media is reported as loading, as tvOS does.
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
/// away, or the session it's of is over.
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

/// What lets a sender in, which changes together.
struct LettingIn {
    /// Its pairings, and the PIN or the password it pairs with.
    accessory: Accessory,
    /// What HTTP Digest asks for: the code shown, or the password.
    digest: String,
}

struct Shared {
    kind: Kind,
    /// When packets come is read off it.
    clock: Clock,
    owner: Arc<dyn Owner>,
    letting_in: Mutex<LettingIn>,
    /// Whether it shows a new PIN each time it's asked to, none given.
    new_pins: bool,
    /// Set as it goes away, for its threads to end.
    stopping: AtomicBool,
    /// Its connections, and the session, which change together.
    open: Mutex<Open>,
    /// What its threads wait on, to be woken when it goes away, or when the
    /// session they're of is over, by that session's number; and told as
    /// that changes.
    waiting: Mutex<Vec<(Option<u64>, Waits)>>,
    waiting_changed: Condvar,
}

/// Its connections, and the session set up on one of them.
#[derive(Default)]
struct Open {
    /// The number the last connection was kept as.
    last: u64,
    /// Its connections, to close when it goes away, or when the session
    /// they're of is over, by the number each was kept as: each with that
    /// session's number.
    streams: HashMap<u64, (u64, TcpStream)>,
    /// The session set up last: till another is, though its sender goes.
    session: Option<Session>,
}

impl Open {
    /// Whether the session is the one numbered `number`.
    fn is_in(&self, number: u64) -> bool {
        (self.session.as_ref()).is_some_and(|session| session.number == number)
    }
}

/// What a sender set up on its control connection.
struct Session {
    /// The number its control connection was kept as.
    number: u64,
    /// Where the sender's clock is.
    clock: Option<SocketAddr>,
    /// Where the sender takes resend requests, and the socket to ask from.
    resends: Option<(SocketAddr, Arc<UdpSocket>)>,
    /// The event connection.
    events: EventLink,
    /// What's said on it, once there's to be one.
    outbox: Option<Arc<Mutex<Outbox>>>,
}

impl Shared {
    fn heard(&self, heard: Heard) {
        self.owner.heard(heard);
    }

    /// Have a thread wait on `waits` till it goes away, or the session
    /// numbered `of` is over, woken then; at once if it is.
    fn wait_on(&self, of: Option<u64>, waits: Waits) {
        let mut waiting = lock(&self.waiting);
        waiting.push((of, waits));
        self.waiting_changed.notify_all();
        if self.stopping() || of.is_some_and(|of| self.over(of)) {
            waits.wake();
        }
    }

    /// Take `waits` off what its threads wait on: once they're woken, if
    /// it's going away, so what it is isn't let go of before then.
    fn done_waiting(&self, waits: Waits) {
        lock(&self.waiting).retain(|(_, waiting)| *waiting != waits);
        self.waiting_changed.notify_all();
    }

    /// Keep a connection of the session numbered `of`, or with none a
    /// control connection, to close when it goes away, or that session is
    /// over: the number it's kept as, till it's let go of. None, and it's
    /// closed now, if that was before, or it can't be kept.
    fn keep(&self, of: Option<u64>, stream: &TcpStream) -> Option<u64> {
        if let Ok(kept) = stream.try_clone() {
            let mut open = lock(&self.open);
            if !self.stopping() && of.is_none_or(|of| open.is_in(of)) {
                open.last += 1;
                let number = open.last;
                open.streams.insert(number, (of.unwrap_or(number), kept));
                return Some(number);
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        None
    }

    /// Close the connection kept as `number`, which ended, and let go of
    /// it.
    fn let_go(&self, number: u64) {
        if let Some((_, stream)) = lock(&self.open).streams.remove(&number) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Whether the connection kept as `number` wasn't let go of.
    fn keeps(&self, number: u64) -> bool {
        lock(&self.open).streams.contains_key(&number)
    }

    /// Have the session be the one of the control connection kept as
    /// `number`, whose sender sets it up, if it isn't yet. The one before is
    /// over: its connections are closed, and its threads woken to end.
    /// Whether it is, as a connection let go of sets up nothing more.
    fn begin(&self, number: u64) -> bool {
        let before = {
            let mut open = lock(&self.open);
            if open.is_in(number) {
                return true;
            }
            if !open.streams.contains_key(&number) {
                return false;
            }
            let before = open.session.replace(Session {
                number,
                clock: None,
                resends: None,
                events: EventLink::Waiting,
                outbox: None,
            });
            let Some(before) = before else {
                return true;
            };
            open.streams.retain(|_, (of, stream)| {
                let over = *of == before.number;
                if over {
                    let _ = stream.shutdown(Shutdown::Both);
                }
                !over
            });
            before.number
        };
        // Held while its threads wake, as when it goes away.
        for (of, waits) in lock(&self.waiting).iter() {
            if *of == Some(before) {
                waits.wake();
            }
        }
        self.heard(Heard::Replaced);
        true
    }

    /// What `change` makes of the session, if it's still the one numbered
    /// `number`.
    fn in_session<T>(&self, number: u64, change: impl FnOnce(&mut Session) -> T) -> Option<T> {
        let mut open = lock(&self.open);
        let session = open.session.as_mut();
        session
            .filter(|session| session.number == number)
            .map(change)
    }

    /// Whether the session numbered `number` is over, or it's going away.
    fn over(&self, number: u64) -> bool {
        self.stopping() || !lock(&self.open).is_in(number)
    }

    /// Tell the owner what it `heard` in the session numbered `number`,
    /// unless another took over: whether it did.
    fn heard_in(&self, number: u64, heard: Heard) -> bool {
        let is_in = lock(&self.open).is_in(number);
        if is_in {
            self.heard(heard);
        }
        is_in
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }
}

/// An AirPlay receiver, which accepts senders until it is dropped.
pub struct Receiver {
    address: SocketAddr,
    shared: Arc<Shared>,
}

impl Receiver {
    /// Starts to accept connections, and reports everything to `owner`.
    ///
    /// Senders cannot find the receiver until you call
    /// [`announce`](Self::announce).
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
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
            letting_in: Mutex::new(LettingIn { accessory, digest }),
            new_pins,
            stopping: AtomicBool::new(false),
            open: Mutex::default(),
            waiting: Mutex::default(),
            waiting_changed: Condvar::new(),
        });
        let accepting = Arc::clone(&shared);
        let waits = Waits::Listener(address);
        shared.wait_on(None, waits);
        thread::Builder::new()
            .name("airplay receiver".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if accepting.stopping() {
                        break;
                    }
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let Some(number) = accepting.keep(None, &stream) else {
                        continue;
                    };
                    accepting.heard(Heard::Connected);
                    let shared = Arc::clone(&accepting);
                    thread::spawn(move || {
                        serve(stream, number, &shared);
                        shared.let_go(number);
                        shared.heard(Heard::Closed);
                    });
                }
                accepting.done_waiting(waits);
            })?;
        Ok(Self { address, shared })
    }

    /// Returns the address of the receiver, with the port that is in use.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Returns the long-term public key, with which senders recognize the
    /// receiver.
    pub fn public_key(&self) -> [u8; 32] {
        lock(&self.shared.letting_in).accessory.identity().public()
    }

    /// Returns the senders that paired with the PIN.
    pub fn paired(&self) -> Vec<Paired> {
        lock(&self.shared.letting_in)
            .accessory
            .paired()
            .iter()
            .map(|controller| Paired {
                id: controller.id.clone(),
                key: controller.key,
            })
            .collect()
    }

    /// Removes the pairing of the sender `id`. The sender must pair again.
    pub fn forget(&self, id: &str) {
        lock(&self.shared.letting_in).accessory.forget(id);
    }

    /// Changes the PIN or the code that the receiver shows and accepts.
    pub fn show_code(&self, code: &str) {
        let mut letting_in = lock(&self.shared.letting_in);
        code.clone_into(&mut letting_in.digest);
        letting_in.accessory.keep_pin(code);
    }

    /// Changes the password.
    pub fn change_password(&self, password: &str) {
        let mut letting_in = lock(&self.shared.letting_in);
        password.clone_into(&mut letting_in.digest);
        if self.shared.kind == Kind::Tv(Access::Password) {
            letting_in.accessory.take_transient(password);
        }
    }

    /// Sends `command` on the event connection, as soon as the sender is
    /// connected to it.
    pub fn say(&self, command: Dictionary) {
        let outbox = {
            let open = lock(&self.shared.open);
            open.session
                .as_ref()
                .and_then(|session| session.outbox.clone())
        };
        if let Some(outbox) = outbox {
            lock(&outbox).say(command);
        }
    }

    /// Ends the session. A receiver does this by closing the event connection.
    pub fn end_session(&self) {
        if let Some(session) = &mut lock(&self.shared.open).session {
            let link = std::mem::replace(&mut session.events, EventLink::Ended);
            if let EventLink::Open(stream) = link {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    /// Asks the sender to send `count` packets again, from the sequence number
    /// `first`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no stream of sound, or if the request
    /// cannot be sent.
    pub fn ask_again(&self, first: u16, count: u16) -> io::Result<()> {
        let resends = {
            let open = lock(&self.shared.open);
            open.session
                .as_ref()
                .and_then(|session| session.resends.clone())
        };
        let (to, socket) = resends.ok_or_else(|| io::Error::other("no stream set up"))?;
        socket.send_to(&receiver::resend_request(first, count), to)?;
        Ok(())
    }

    /// Returns `true` if the clock of the sender answers. It answers as long
    /// as a session runs.
    pub fn has_clock(&self) -> bool {
        let at = {
            let open = lock(&self.shared.open);
            open.session.as_ref().and_then(|session| session.clock)
        };
        at.and_then(time_at).is_some()
    }

    /// Removes the receiver from the network. It closes all connections and
    /// accepts no new ones.
    pub fn stop(&self) {
        if self.shared.stopping.swap(true, Ordering::Relaxed) {
            return;
        }
        for (_, (_, stream)) in lock(&self.shared.open).streams.drain() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        // Held while its threads wake, which let go of what they wait on
        // only then.
        let waiting = lock(&self.shared.waiting);
        for (_, waits) in waiting.iter() {
            waits.wake();
        }
    }

    /// Announces the receiver with mDNS until the returned value is dropped.
    ///
    /// `features` has the format `0x4A7FDFD5,0x3C177FDE`. See
    /// [`Features`](crate::Features).
    ///
    /// # Errors
    ///
    /// Returns an error if the announcement cannot start.
    pub fn announce(&self, name: &str, model: &str, features: &str) -> Result<Announced> {
        let services = self.services(name, model, features);
        Ok(Announced::start(&self.host(), &services)?)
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
        Ok(Announced::start_on(port, &self.host(), &services)?)
    }

    /// The name its addresses go by: its own, as its id makes it.
    fn host(&self) -> String {
        let id = lock(&self.shared.letting_in)
            .accessory
            .identity()
            .id()
            .replace(':', "");
        format!("airplay-{}.local.", id.to_lowercase())
    }

    /// Returns the mDNS services that [`announce`](Self::announce) announces.
    ///
    /// An AirPlay 1 speaker has only `_raop._tcp`. All other receivers also
    /// have `_airplay._tcp`.
    pub fn services(&self, name: &str, model: &str, features: &str) -> Vec<Service> {
        let (id, public_key) = {
            let letting_in = lock(&self.shared.letting_in);
            let identity = letting_in.accessory.identity();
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

/// A control connection: the number it's kept as, which is that of the
/// session set up on it; this end's address, which what it sets up listens
/// at; and the sender's, where its clock and resend requests are.
#[derive(Clone, Copy)]
struct Control {
    number: u64,
    here: IpAddr,
    sender: IpAddr,
}

/// How sound comes, and how it's coded.
type Coded = (Encryption, Format);

/// One connection, kept as `number`: requests in, answers out, encrypted
/// once paired; till another sender takes over from the session set up on
/// it.
fn serve(stream: TcpStream, number: u64, shared: &Arc<Shared>) {
    let (Ok(here), Ok(sender)) = (stream.local_addr(), stream.peer_addr()) else {
        return;
    };
    let on = Control {
        number,
        here: here.ip(),
        sender: sender.ip(),
    };
    let mut link = Link::with_clock(stream, shared.clock.clone());
    let mut reader = Reader::default();
    // The session's secret, for the event connection's keys.
    let mut secret: Option<Vec<u8>> = None;
    // What a TV that asks by HTTP Digest asks with, and whether it was
    // given what it asks for.
    let nonce = pairing::hex::uuid();
    // Pair-verify under way on this connection.
    let mut verifying = Verifying::default();
    // What AirPlay 1's ANNOUNCE said of the sound that SETUP sets up.
    let mut announced = (Encryption::None, Format::PCM);
    let mut let_in = false;
    while let Ok(Some(request)) = reader.read(&mut link) {
        // Closed, it may have been asked more before.
        if !shared.keeps(number) {
            break;
        }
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
            let secret = secret.as_deref();
            answer(
                shared,
                &received,
                secret,
                on,
                &mut verifying,
                &mut announced,
            )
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
    let code = lock(&shared.letting_in).digest.clone();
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
    on: Control,
    verifying: &mut Verifying,
    announced: &mut Coded,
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
        ("POST", "/pair-verify") => pairing(
            lock(&shared.letting_in)
                .accessory
                .verify(verifying, &request.body),
        ),
        ("GET", "/info") => match shared.owner.info() {
            Some(info) => Reply::ok().plist(info),
            None => Reply::status(404),
        },
        ("ANNOUNCE", _) => announce(shared, request, announced),
        ("SETUP", _) if request.header("Transport").is_some() => {
            setup_v1(shared, request, *announced, on)
        }
        ("SETUP", _) => setup(shared, request, secret, on),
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
        ("POST", "/command") => command(shared, request, on),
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
    let mut letting_in = lock(&shared.letting_in);
    if shared.new_pins {
        let pin = new_pin();
        letting_in.accessory.keep_pin(&pin);
        if shared.kind.asks_by_digest() {
            letting_in.digest = pin;
        }
    }
    let pin = letting_in.accessory.pin().unwrap_or_default().to_owned();
    drop(letting_in);
    shared.heard(Heard::ShowPin(pin));
}

/// A pair-setup message answered, and a sender that paired with it told
/// of, to keep.
fn pair_setup(shared: &Shared, request: &Received) -> Reply {
    let result = lock(&shared.letting_in).accessory.setup(&request.body);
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
/// takes sound only encrypted, a stream without the key. What it says is
/// `announced`, for the SETUP after it on the same connection.
fn announce(shared: &Shared, request: &Received, announced: &mut Coded) -> Reply {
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
    let encryption = match (key, iv) {
        (Some(key), Some(iv)) => Encryption::Aes { key, iv },
        _ if shared.kind == Kind::EncryptedSpeaker => return Reply::status(400),
        _ => Encryption::None,
    };
    *announced = (encryption, format);
    Reply::ok()
}

/// What a SETUP is answered on a connection another sender took over from,
/// which hears it only if it wasn't closed yet: the session isn't there.
const NO_SESSION: u16 = 454;

/// AirPlay 1's SETUP of the sound `announced`: the sender's ports in the
/// Transport header, ours in the answer's.
fn setup_v1(shared: &Arc<Shared>, request: &Received, announced: Coded, on: Control) -> Reply {
    let transport = request.header("Transport").unwrap_or_default();
    let resends = transport
        .split(';')
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| *name == "control_port")
        .and_then(|(_, port)| port.parse::<u16>().ok());
    if !shared.begin(on.number) {
        return Reply::status(NO_SESSION);
    }
    let Ok((data, control)) = take_sound(shared, announced, resends, on) else {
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
fn setup(shared: &Arc<Shared>, request: &Received, secret: Option<&[u8]>, on: Control) -> Reply {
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
        if !shared.begin(on.number) {
            return Reply::status(NO_SESSION);
        }
        if unsigned(stream.get("type")) == Some(BUFFERED) {
            let Ok(data) = take_buffered(shared, encryption, on) else {
                return Reply::status(500);
            };
            let mut answer = Dictionary::new();
            answer.insert("type".into(), int(BUFFERED));
            answer.insert("dataPort".into(), int(data.into()));
            answer.insert("audioBufferSize".into(), int(BUFFER_SIZE));
            return streams(answer);
        }
        let resends = port(stream, "controlPort");
        let Ok((data, control)) = take_sound(shared, (encryption, format), resends, on) else {
            return Reply::status(500);
        };
        let mut answer = Dictionary::new();
        answer.insert("type".into(), int(0x60));
        answer.insert("dataPort".into(), int(data.into()));
        answer.insert("controlPort".into(), int(control.into()));
        return streams(answer);
    }
    if !shared.begin(on.number) {
        return Reply::status(NO_SESSION);
    }
    if let Some(port) = port(&body, "timingPort") {
        ask_the_time(shared, on.number, SocketAddr::new(on.sender, port));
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
        && let Ok(port) = talk_back(shared, keys, on)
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
fn command(shared: &Shared, request: &Received, on: Control) -> Reply {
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
        let outbox = shared.in_session(on.number, |session| session.outbox.clone());
        if let Some(outbox) = outbox.flatten() {
            lock(&outbox).say(answer);
        }
    }
    Reply::ok()
}

/// Ask the clock at `at`, of the sender of the session numbered `number`,
/// the time, and tell what it answered.
fn ask_the_time(shared: &Shared, number: u64, at: SocketAddr) {
    shared.in_session(number, |session| session.clock = Some(at));
    let answer = time_at(at);
    shared.heard_in(number, Heard::Clock { at, answer });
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
fn talk_back(shared: &Arc<Shared>, keys: Option<Keys>, on: Control) -> io::Result<u16> {
    let listener = TcpListener::bind((on.here, 0))?;
    let at = listener.local_addr()?;
    let outbox = Arc::<Mutex<Outbox>>::default();
    let number = on.number;
    shared.in_session(number, |session| {
        session.outbox = Some(Arc::clone(&outbox));
        // Not yet ended, though the one it had before was.
        session.events = EventLink::Waiting;
    });
    let waits = Waits::Listener(at);
    shared.wait_on(Some(number), waits);
    let shared = Arc::clone(shared);
    thread::spawn(move || {
        let taken = listener.accept();
        shared.done_waiting(waits);
        let Ok((stream, _)) = taken else {
            return;
        };
        shared.owner.taking_events();
        if shared.stopping() {
            return;
        }
        let taken = shared.in_session(number, |session| {
            if matches!(session.events, EventLink::Ended) {
                return false;
            }
            if let Ok(stream) = stream.try_clone() {
                session.events = EventLink::Open(stream);
            }
            true
        });
        if taken != Some(true) {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        let Some(kept) = shared.keep(Some(number), &stream) else {
            return;
        };
        let Ok(writing) = stream.try_clone() else {
            return;
        };
        {
            let mut outbox = lock(&outbox);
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
            let status = answer.status();
            if !shared.heard_in(number, Heard::EventAnswer { status, first }) {
                break;
            }
            first = false;
        }
        shared.let_go(kept);
        shared.heard_in(number, Heard::EventsClosed);
    });
    Ok(at.port())
}

/// The event connection, as the session it's for goes.
enum EventLink {
    /// Not yet: not set up, or the sender not on it.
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

/// Take sound, `coded` so, on a data port and a control port, which it
/// gives; `resends` is the port where the sender takes requests to send
/// packets again.
fn take_sound(
    shared: &Arc<Shared>,
    coded: Coded,
    resends: Option<u16>,
    on: Control,
) -> io::Result<(u16, u16)> {
    let (encryption, format) = coded;
    let number = on.number;
    let data = UdpSocket::bind((on.here, 0))?;
    let control = Arc::new(UdpSocket::bind((on.here, 0))?);
    let (data_at, control_at) = (data.local_addr()?, control.local_addr()?);
    if let Some(port) = resends {
        let to = SocketAddr::new(on.sender, port);
        shared.in_session(number, |session| {
            session.resends = Some((to, Arc::clone(&control)));
        });
    }
    let on_data = Arc::clone(shared);
    let waits = Waits::Socket(data_at);
    shared.wait_on(Some(number), waits);
    thread::spawn(move || {
        // Room for a packet of 24-bit stereo, which is past a usual MTU.
        let mut buffer = [0; 4096];
        while let Ok(n) = data.recv(&mut buffer) {
            if on_data.over(number) {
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
    shared.wait_on(Some(number), waits);
    thread::spawn(move || {
        // Room for a packet of 24-bit stereo, which is past a usual MTU.
        let mut buffer = [0; 4096];
        while let Ok(n) = control.recv(&mut buffer) {
            if on_control.over(number) {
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
fn take_buffered(shared: &Arc<Shared>, encryption: Encryption, on: Control) -> io::Result<u16> {
    let session = on.number;
    let listener = TcpListener::bind((on.here, 0))?;
    let at = listener.local_addr()?;
    let on_data = Arc::clone(shared);
    let waits = Waits::Listener(at);
    shared.wait_on(Some(session), waits);
    thread::spawn(move || {
        let accepted = listener.accept();
        on_data.done_waiting(waits);
        let Ok((mut stream, _)) = accepted else {
            return;
        };
        let Some(number) = on_data.keep(Some(session), &stream) else {
            return;
        };
        while let Some(packet) = framed(&mut stream) {
            if on_data.over(session) {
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
