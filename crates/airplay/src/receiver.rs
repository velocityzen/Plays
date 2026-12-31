//! A TV or speaker that other devices play to.
//!
//! A [`Receiver`] accepts connections, pairs, decrypts, decodes the sound, and
//! announces itself with mDNS. It does not play media itself. Your
//! implementation of [`Owner`] gets everything that senders do, and reports
//! what plays.
//!
//! The state of the receiver is a [`Core`], which contains your owner. You
//! hold the core behind a lock of your own, and implement [`Keeper`] so that
//! the threads of the receiver can reach it.
//!
//! The receiver has one session at a time. A sender that sets up a session
//! takes over from the sender before it, whose connections the receiver
//! closes.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{iter, mem, thread};

use network::clock::Clock;
use network::listening::{Connections, Limits, Listening, Packets, Stopper, Taken};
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

/// Control connections open at once.
const LIMITS: Limits = Limits {
    all: 32,
    from_one: 16,
};
/// The connections of a session's own: the sender's one, for events or for
/// buffered sound.
const ONE: Limits = Limits {
    all: 1,
    from_one: 1,
};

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
    /// The address to accept connections at. Use `0.0.0.0` for all addresses
    /// of this computer.
    pub address: IpAddr,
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
    /// A sender paired with the PIN. After this, [`Owner::store`] gets the
    /// identity with this sender.
    Paired(Paired),
    /// A playback command from `/play`, `/rate`, `/scrub` or `/stop`.
    Told(Told),
    /// A new volume, in decibels.
    Volume(f32),
    /// The result of a request for the time of the sender.
    Clock {
        /// The address of the clock of the sender. [`ask_clock`] asks it
        /// again.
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
/// The receiver calls these methods while it holds the [`Core`], so they must
/// not wait. Only `heard`, `playback_info` and `command` are required. The
/// others have defaults for a normal receiver.
pub trait Owner: Send + 'static {
    /// Gets a report about something that a sender did.
    fn heard(&mut self, heard: Heard);

    /// Stores the identity, whose paired senders changed: one paired with the
    /// PIN, or [`Core::forget`] removed one.
    fn store(&mut self, _identity: &Identity) {}

    /// Returns the playback status for `/playback-info`.
    ///
    /// [`ready`] creates a suitable dictionary. Return an empty one if nothing
    /// plays.
    ///
    /// # Errors
    ///
    /// Returns the HTTP status code to send if the receiver refuses to answer.
    fn playback_info(&mut self) -> std::result::Result<Dictionary, u16>;

    /// Carries out a command from the remote-control stream.
    ///
    /// `command` is the command as the sender sent it. `told` is its meaning,
    /// if this crate knows it. The receiver sends the returned dictionary on
    /// the event connection. For [`Told::Asked`], return the playback status
    /// from [`queue_info`]. `None` sends no answer.
    fn command(&mut self, command: Dictionary, told: Option<Told>) -> Option<Dictionary>;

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

    /// Returns `true` if a TV accepts a remote-control stream. If not, senders
    /// use `/play`.
    fn takes_queue(&self) -> bool {
        true
    }

    /// Returns `true` if SETUP gives an event connection. The answers to
    /// commands from the queue use this connection.
    fn gives_events(&self) -> bool {
        true
    }
}

/// Holds the [`Core`] of a receiver behind a lock.
///
/// The threads of the receiver reach the core only through this trait. They
/// do not hold the core while they call the methods other than
/// [`with`](Self::with), so these methods can wait.
pub trait Keeper: Send + Sync + 'static {
    /// The owner in the core.
    type Owner: Owner;

    /// Locks the core, calls `act` with it, and returns the result of `act`.
    fn with<T>(&self, act: impl FnOnce(&mut Core<Self::Owner>) -> T) -> T;

    /// Runs before an answer is sent, and chooses how to send it. The answer
    /// waits until this method returns.
    fn deliver(&self, _request: &Received) -> Delivery {
        Delivery::Whole
    }

    /// Runs after a sender opened the event connection, and before the
    /// receiver uses it. The connection waits until this method returns.
    fn taking_events(&self) {}

    /// Runs before the owner gets a packet of sound. The sound waits until
    /// this method returns.
    fn taking_sound(&self) {}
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

/// The event connection, as the session it's for goes.
enum Saying {
    /// The sender isn't on it yet: what's to be said once it is.
    Waiting(Vec<Dictionary>),
    /// The sender's on it: its writing half, and the last CSeq.
    Open(Writing, u32),
    /// It's over: nothing more is said, and a sender on it after is closed
    /// as it's taken.
    Ended,
}

/// The event connection of a session, on which a receiver talks to its
/// sender.
///
/// [`Core::events`] returns it. You can clone it, and use it without the core.
#[derive(Clone)]
pub struct Events {
    /// Told by whoever has something to say, while its own thread reads the
    /// answers.
    saying: Arc<Mutex<Saying>>,
    /// The connection, to close.
    connections: Arc<Connections>,
}

impl Events {
    fn new() -> Self {
        Self {
            saying: Arc::new(Mutex::new(Saying::Waiting(Vec::new()))),
            connections: Connections::new(ONE),
        }
    }

    /// Sends `command`, as soon as the sender is connected.
    ///
    /// This can wait for a sender that does not read. For this reason, do not
    /// hold the core while you call it.
    pub fn say(&self, command: Dictionary) {
        match &mut *lock(&self.saying) {
            Saying::Waiting(queued) => queued.push(command),
            Saying::Open(writing, cseq) => say_on(writing, cseq, Some(command)),
            Saying::Ended => {}
        }
    }

    /// Ends the session. A receiver does this by closing the event connection.
    pub fn end(&self) {
        // Closed first, what's being said to a sender that doesn't read
        // fails, and lets go of the lock.
        self.connections.close_unless(|_| false);
        *lock(&self.saying) = Saying::Ended;
        // And one the sender got on in between.
        self.connections.close_unless(|_| false);
    }

    /// Say on `writing` nothing, as receivers do at first, then what's
    /// queued, and what's to be said from now on. Not if it's over: whether
    /// it isn't.
    fn open(&self, mut writing: Writing) -> bool {
        let mut saying = lock(&self.saying);
        let Saying::Waiting(queued) = &mut *saying else {
            return false;
        };
        let queued = mem::take(queued).into_iter().map(Some);
        let mut cseq = 0;
        for command in iter::once(None).chain(queued) {
            say_on(&mut writing, &mut cseq, command);
        }
        *saying = Saying::Open(writing, cseq);
        true
    }
}

/// Post `command`, or nothing, on the event connection, if it can be.
fn say_on(writing: &mut Writing, cseq: &mut u32, command: Option<Dictionary>) {
    if let Err(err) = post(writing, cseq, command) {
        log::debug!("airplay receiver: saying: {err}");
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

/// Takes the packets of a session's sound, till it's dropped.
enum Sound {
    /// At a port for packets.
    Packets(Arc<Stopper>),
    /// At a port for a connection: buffered sound's.
    Buffered { _listening: Listening },
}

impl Drop for Sound {
    fn drop(&mut self) {
        match self {
            Self::Packets(stopper) => {
                stopper.stop();
            }
            // Closed as it's dropped.
            Self::Buffered { .. } => {}
        }
    }
}

/// What a sender set up on its control connection. Dropped, it's over: its
/// connections are closed, and its threads end.
struct Session {
    /// The number of its control connection.
    number: u64,
    /// Where the sender takes resend requests, and the socket to ask from.
    resends: Option<(SocketAddr, UdpSocket)>,
    talking: Option<Talking>,
    sound: Vec<Sound>,
}

/// The event connection of a session, and what takes it. Dropped, it's over
/// for whoever still has something to say on it.
struct Talking {
    events: Events,
    _listening: Listening,
}

impl Drop for Talking {
    fn drop(&mut self) {
        self.events.end();
    }
}

/// The state of a [`Receiver`]: its identity, the senders that paired with
/// it, what it asks senders for, and the session.
///
/// You hold it, behind a lock that a [`Keeper`] opens for the threads of the
/// receiver.
pub struct Core<O> {
    /// Your part of the state, which gets what senders do.
    pub owner: O,
    kind: Kind,
    /// Its pairings, and the PIN or the password it pairs with.
    accessory: Accessory,
    /// What HTTP Digest asks for: the code shown, or the password.
    digest: String,
    /// Whether it shows a new PIN each time it's asked to, none given.
    new_pins: bool,
    /// The session set up last: till another is, though its sender goes.
    session: Option<Session>,
}

impl<O: Owner> Core<O> {
    /// Creates the state of a receiver that no sender is connected to.
    ///
    /// `secret` is the PIN, the code or the password, depending on the
    /// [`Access`] in `kind`. If it is empty and the receiver uses a PIN, the
    /// receiver chooses a new PIN each time.
    pub fn new(kind: Kind, identity: Identity, secret: &str, owner: O) -> Self {
        let shows_pins = matches!(kind, Kind::Tv(Access::Pin) | Kind::OldTv(Access::Pin));
        // With none given, a new PIN each time one is shown, from the start.
        let new_pins = shows_pins && secret.is_empty();
        let secret = match new_pins {
            true => new_pin(),
            false => secret.to_owned(),
        };
        let Identity { id, key, paired } = identity;
        let paired = paired
            .into_iter()
            .map(|Paired { id, key }| Controller { id, key })
            .collect();
        let mut accessory = Accessory::new(pairing::Identity::from_secret(id, key), paired);
        accessory.keep_pin(if shows_pins { &secret } else { "" });
        accessory.take_transient(match kind {
            Kind::Tv(Access::Password) => &secret,
            _ => TRANSIENT_PIN,
        });
        let digest = match kind {
            Kind::OldTv(Access::Pin | Access::Password) | Kind::Tv(Access::Password) => secret,
            _ => String::new(),
        };
        Self {
            owner,
            kind,
            accessory,
            digest,
            new_pins,
            session: None,
        }
    }

    /// Returns the identity of the receiver, with the senders that paired with
    /// the PIN.
    pub fn identity(&self) -> Identity {
        let identity = self.accessory.identity();
        Identity {
            id: identity.id().to_owned(),
            key: identity.secret(),
            paired: self.paired(),
        }
    }

    /// Returns the senders that paired with the PIN.
    pub fn paired(&self) -> Vec<Paired> {
        self.accessory
            .paired()
            .iter()
            .map(|controller| Paired {
                id: controller.id.clone(),
                key: controller.key,
            })
            .collect()
    }

    /// Removes the pairing of the sender `id`, and has the owner store the
    /// identity without it. The sender must pair again.
    pub fn forget(&mut self, id: &str) {
        if self.accessory.forget(id) {
            let identity = self.identity();
            self.owner.store(&identity);
        }
    }

    /// Changes the PIN or the code that the receiver shows and accepts.
    pub fn show_code(&mut self, code: &str) {
        code.clone_into(&mut self.digest);
        self.accessory.keep_pin(code);
    }

    /// Changes the password.
    pub fn change_password(&mut self, password: &str) {
        password.clone_into(&mut self.digest);
        if self.kind == Kind::Tv(Access::Password) {
            self.accessory.take_transient(password);
        }
    }

    /// Returns the event connection of the session, if SETUP gave one.
    pub fn events(&self) -> Option<Events> {
        let talking = self.session.as_ref()?.talking.as_ref()?;
        Some(talking.events.clone())
    }

    /// Asks the sender to send `count` packets again, from the sequence number
    /// `first`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no stream of sound, or if the request
    /// cannot be sent.
    pub fn ask_again(&self, first: u16, count: u16) -> io::Result<()> {
        let (to, socket) = self
            .session
            .as_ref()
            .and_then(|session| session.resends.as_ref())
            .ok_or_else(|| io::Error::other("no stream set up"))?;
        socket.send_to(&receiver::resend_request(first, count), to)?;
        Ok(())
    }

    /// Have the session be the one of the control connection numbered
    /// `number`, one of those `open`, whose sender sets it up, if it isn't
    /// yet. The one before is over. Whether it is, as a connection let go of
    /// sets up nothing more.
    fn begin(&mut self, number: u64, open: &Connections) -> bool {
        if self.is_in(number) {
            return true;
        }
        let mut open = open.open();
        if !open.contains_key(&number) {
            return false;
        }
        let session = Session {
            number,
            resends: None,
            talking: None,
            sound: Vec::new(),
        };
        let Some(before) = self.session.replace(session) else {
            return true;
        };
        // Let go of, so what it still asks isn't heard.
        if let Some(control) = open.remove(&before.number) {
            control.close();
        }
        drop(open);
        drop(before);
        self.owner.heard(Heard::Replaced);
        true
    }

    /// Whether the session is the one numbered `number`.
    fn is_in(&self, number: u64) -> bool {
        (self.session.as_ref()).is_some_and(|session| session.number == number)
    }

    /// What `change` makes of the session, if it's still the one numbered
    /// `number`.
    fn in_session<T>(&mut self, number: u64, change: impl FnOnce(&mut Session) -> T) -> Option<T> {
        let session = self.session.as_mut();
        session
            .filter(|session| session.number == number)
            .map(change)
    }

    /// Tell the owner what it `heard` in the session numbered `number`,
    /// unless that's over: whether it did.
    fn heard_in(&mut self, number: u64, heard: Heard) -> bool {
        let is_in = self.is_in(number);
        if is_in {
            self.owner.heard(heard);
        }
        is_in
    }

    /// Tell the owner what it `heard` on the event connection `events`,
    /// unless its session is over, or set up another: whether it did.
    fn heard_on(&mut self, events: &Events, heard: Heard) -> bool {
        let is_on = (self.events()).is_some_and(|now| Arc::ptr_eq(&now.saying, &events.saying));
        if is_on {
            self.owner.heard(heard);
        }
        is_on
    }
}

/// What the threads of a receiver know of it, which doesn't change.
struct Site {
    kind: Kind,
    id: String,
    public_key: [u8; 32],
    /// When packets come is read off it.
    clock: Clock,
    /// Its control connections: one let go of, as another sender took over
    /// from it, isn't there, though it's still being closed.
    connections: Arc<Connections>,
}

/// What each thread of a receiver has: what it is, and its core.
struct Serving<K> {
    site: Arc<Site>,
    keeper: Arc<K>,
}

impl<K> Clone for Serving<K> {
    fn clone(&self) -> Self {
        Self {
            site: Arc::clone(&self.site),
            keeper: Arc::clone(&self.keeper),
        }
    }
}

/// An AirPlay receiver, which accepts senders until it is dropped.
///
/// When you drop it, it leaves the network and ends the session. All its
/// connections are closed after the drop. The [`Core`] stays with you.
pub struct Receiver<K: Keeper> {
    serving: Serving<K>,
    address: SocketAddr,
    /// Till it's dropped.
    listening: Option<Listening>,
}

impl<K: Keeper> Receiver<K> {
    /// Starts to accept connections, and reports everything to the owner in
    /// the core that `keeper` holds.
    ///
    /// Senders cannot find the receiver until you call
    /// [`announce`](Self::announce).
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    pub fn start(config: Config, keeper: Arc<K>) -> io::Result<Self> {
        let Config { address, clock } = config;
        let connections = Connections::new(LIMITS);
        let site = keeper.with(|core| {
            let identity = core.accessory.identity();
            Site {
                kind: core.kind,
                id: identity.id().to_owned(),
                public_key: identity.public(),
                clock,
                connections: Arc::clone(&connections),
            }
        });
        let serving = Serving {
            site: Arc::new(site),
            keeper,
        };
        let taking = serving.clone();
        let serve = move |taken: Taken| taking.take(taken);
        let listening = serving.listen(address, "airplay receiver", connections, serve)?;
        Ok(Self {
            serving,
            address: listening.address(),
            listening: Some(listening),
        })
    }

    /// Returns the address of the receiver, with the port that is in use.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Returns the long-term public key, with which senders recognize the
    /// receiver.
    pub fn public_key(&self) -> [u8; 32] {
        self.serving.site.public_key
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
        let id = self.serving.site.id.replace(':', "");
        format!("airplay-{}.local.", id.to_lowercase())
    }

    /// Returns the mDNS services that [`announce`](Self::announce) announces.
    ///
    /// An AirPlay 1 speaker has only `_raop._tcp`. All other receivers also
    /// have `_airplay._tcp`.
    pub fn services(&self, name: &str, model: &str, features: &str) -> Vec<Service> {
        let Site {
            kind,
            id,
            public_key,
            ..
        } = &*self.serving.site;
        let flags = format!("{:#x}", kind.flags());
        let public_key = hex(public_key);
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

impl<K: Keeper> Drop for Receiver<K> {
    fn drop(&mut self) {
        // It takes none more, and closes those it has.
        self.listening = None;
        // Let go of, they set up nothing more, nor is what they ask heard.
        self.serving.site.connections.open().clear();
        let session = self.serving.keeper.with(|core| core.session.take());
        drop(session);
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

/// How sound comes, and how it's coded.
type Coded = (Encryption, Format);

/// A control connection, and what its sender said on it.
struct Control {
    /// Its number, which is that of the session set up on it.
    number: u64,
    /// This end's address, which what it sets up listens at.
    here: IpAddr,
    /// The sender's, where its clock and resend requests are.
    sender: IpAddr,
    /// What a TV that asks by HTTP Digest asks with, and whether it was
    /// given what it asks for.
    nonce: String,
    let_in: bool,
    /// Pair-verify under way on it.
    verifying: Verifying,
    /// What AirPlay 1's ANNOUNCE said of the sound that SETUP sets up.
    announced: Coded,
    /// The session's secret once paired, for the event connection's keys.
    secret: Option<Vec<u8>>,
}

/// What's left to do for a request, once the core is let go of.
enum Next {
    /// Send its answer.
    Reply(Reply),
    /// Say this on the event connection, and answer it's done.
    Say(Events, Dictionary),
    /// Set up sound, as AirPlay 1's SETUP says.
    SetUpV1,
    /// Set up what AirPlay 2's SETUP says.
    SetUp,
}

impl From<Reply> for Next {
    fn from(reply: Reply) -> Self {
        Self::Reply(reply)
    }
}

impl<K: Keeper> Serving<K> {
    /// Listen at `here`, each connection served with `serve`, and kept in
    /// `connections`.
    fn listen(
        &self,
        here: IpAddr,
        name: &str,
        connections: Arc<Connections>,
        serve: impl Fn(Taken) + Send + Sync + 'static,
    ) -> io::Result<Listening> {
        let timed = (connections, self.site.clock.clone());
        Listening::start((here, 0).into(), name, timed, |_| true, serve)
    }

    /// Tell the owner what it `heard` in the session numbered `number`,
    /// unless that's over: whether it did.
    fn heard_in(&self, number: u64, heard: Heard) -> bool {
        self.keeper.with(|core| core.heard_in(number, heard))
    }

    /// Serve the control connection `taken`, then close it.
    fn take(&self, taken: Taken) {
        self.keeper.with(|core| core.owner.heard(Heard::Connected));
        if let Err(err) = self.serve(&taken) {
            log::debug!("airplay receiver: from {}: {err}", taken.from);
        }
        drop(taken);
        self.keeper.with(|core| core.owner.heard(Heard::Closed));
    }

    /// Requests in, answers out, encrypted once paired; till another sender
    /// takes over from the session set up on the connection.
    fn serve(&self, taken: &Taken) -> io::Result<()> {
        let stream = taken.stream.try_clone()?;
        let mut on = Control {
            number: taken.number(),
            here: stream.local_addr()?.ip(),
            sender: stream.peer_addr()?.ip(),
            nonce: pairing::hex::uuid(),
            let_in: false,
            verifying: Verifying::default(),
            announced: (Encryption::None, Format::PCM),
            secret: None,
        };
        let mut link = Link::with_clock(stream, self.site.clock.clone());
        let mut reader = Reader::default();
        while let Some(request) = reader.read(&mut link)? {
            let (method, uri, version) = request.words();
            let received = Received {
                method: method.to_owned(),
                uri: uri.to_owned(),
                headers: request.headers.clone(),
                body: request.body.clone(),
                sealed: matches!(link, Link::Sealed(_)),
            };
            let Some(reply) = self.reply(&received, &mut on) else {
                break;
            };
            let cut = self.keeper.deliver(&received) == Delivery::Cut;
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
            link.write_all(&sent)?;
            if let Some(paired) = reply.secret {
                let Link::Plain(stream) = link else { break };
                link = Link::Sealed(Sealed::new(stream, channel::control(&paired).swapped()));
                on.secret = Some(paired);
            }
        }
        Ok(())
    }

    /// The answer to `request`, done; none if the connection was let go of,
    /// which may have been asked more before.
    fn reply(&self, request: &Received, on: &mut Control) -> Option<Reply> {
        let next = self.keeper.with(|core| {
            let kept = self.site.connections.open().contains_key(&on.number);
            kept.then(|| core.answer(request, on))
        })?;
        Some(match next {
            Next::Reply(reply) => reply,
            Next::Say(events, command) => {
                events.say(command);
                Reply::ok()
            }
            Next::SetUpV1 => self.setup_v1(request, on),
            Next::SetUp => self.setup(request, on),
        })
    }
}

impl<O: Owner> Core<O> {
    /// Whether `request` is to be answered 401, asking by HTTP Digest for the
    /// code it shows or its password: by a TV that asks for it, on a
    /// connection not let in yet, for all but pairing. Given it, with the
    /// connection's nonce, the connection is let in.
    fn asks_by_digest(&self, request: &Received, on: &mut Control) -> bool {
        if on.let_in || !self.kind.asks_by_digest() || request.path().starts_with("/pair-") {
            return false;
        }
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
        let nonce = on.nonce.as_str();
        let (method, uri) = (&request.method, &request.uri);
        let expected = digest::response(method, uri, "airplay", nonce, &self.digest);
        on.let_in = field("username") == Some(digest::USER)
            && field("nonce") == Some(nonce)
            && field("uri") == Some(request.uri.as_str())
            && field("response") == Some(expected.as_str());
        !on.let_in
    }

    /// Tell the owner of `request`, and do it: what's left to do for it.
    fn answer(&mut self, request: &Received, on: &mut Control) -> Next {
        self.owner.heard(Heard::Request(request.clone()));
        if self.asks_by_digest(request, on) {
            let asked = format!("Digest realm=\"airplay\", nonce=\"{}\"", on.nonce);
            return Reply::status(401).header("WWW-Authenticate", asked).into();
        }
        let kind = self.kind;
        let before_pairing = matches!(
            (request.method.as_str(), request.path()),
            ("POST", "/pair-pin-start" | "/pair-setup" | "/pair-verify") | ("GET", "/info")
        );
        // An AirPlay 2 receiver takes nothing else until paired.
        if !before_pairing && !request.sealed && kind.airplay2() {
            return Reply::status(403).into();
        }
        if let Some(status) = self.owner.refuses(request) {
            return Reply::status(status).into();
        }
        match (request.method.as_str(), request.path()) {
            ("POST", "/pair-pin-start") => self.show_pin(),
            ("POST", "/pair-setup") => {
                let transient = request.header("X-Apple-HKP") == Some("4");
                if transient && kind == Kind::Tv(Access::Pin) {
                    // A TV that wants its PIN doesn't pair for a session only.
                    return Reply::status(470).into();
                }
                self.pair_setup(request)
            }
            ("POST", "/pair-verify") => {
                pairing(self.accessory.verify(&mut on.verifying, &request.body))
            }
            ("GET", "/info") => match self.owner.info() {
                Some(info) => Reply::ok().plist(info),
                None => Reply::status(404),
            },
            ("ANNOUNCE", _) => announce(kind, request, &mut on.announced),
            ("SETUP", _) if request.header("Transport").is_some() => return Next::SetUpV1,
            ("SETUP", _) => return Next::SetUp,
            ("SET_PARAMETER", _) => {
                let text = String::from_utf8_lossy(&request.body);
                if let Some(db) = text
                    .strip_prefix("volume:")
                    .and_then(|db| db.trim().parse().ok())
                {
                    self.owner.heard(Heard::Volume(db));
                } else if let Some(shown) = shown_by_parameter(request) {
                    self.owner.heard(Heard::Shown(shown));
                }
                Reply::ok()
            }
            ("POST", "/command") if let Some(message) = media_remote_in(&request.body) => {
                self.owner.heard(Heard::Shown(Shown::MediaRemote(message)));
                Reply::ok()
            }
            ("GET_PARAMETER", _) => {
                let db = self.owner.volume_db();
                Reply::ok().body(
                    "text/parameters",
                    format!("volume: {db:.6}\r\n").into_bytes(),
                )
            }
            ("POST", "/play" | "/rate" | "/scrub" | "/stop") | ("GET", "/playback-info") => {
                self.told(request)
            }
            ("POST", "/command") => return self.command(request, on.number),
            ("RECORD" | "FLUSH" | "TEARDOWN" | "OPTIONS", _)
            | ("SETRATEANCHORTIME" | "FLUSHBUFFERED" | "SETPEERS" | "SETPEERSX", _)
            | ("PUT", "/setProperty")
            | ("POST", "/feedback") => Reply::ok(),
            _ => Reply::status(404),
        }
        .into()
    }

    /// Show a PIN, as a sender pairing asks: a new one, for a TV that shows
    /// one each time, which an AirPlay 1 TV asks for by HTTP Digest too.
    fn show_pin(&mut self) -> Reply {
        if self.new_pins {
            let pin = new_pin();
            self.accessory.keep_pin(&pin);
            if self.kind.asks_by_digest() {
                self.digest = pin;
            }
        }
        let pin = self.accessory.pin().unwrap_or_default().to_owned();
        self.owner.heard(Heard::ShowPin(pin));
        Reply::ok()
    }

    /// A pair-setup message answered, and a sender that paired with it told
    /// of, and stored.
    fn pair_setup(&mut self, request: &Received) -> Reply {
        let result = self.accessory.setup(&request.body);
        if let Ok((_, Outcome::Paired(Controller { id, key }))) = &result {
            self.owner.heard(Heard::Paired(Paired {
                id: id.clone(),
                key: *key,
            }));
            let identity = self.identity();
            self.owner.store(&identity);
        }
        pairing(result)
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

/// AirPlay 1's ANNOUNCE: the stream, coded as its `rtpmap` and `fmtp`
/// say, and the key its sound is encrypted with if it is, wrapped with the
/// fakes' key. A codec it doesn't know is refused, and so, by a `kind` that
/// takes sound only encrypted, a stream without the key. What it says is
/// `announced`, for the SETUP after it on the same connection.
fn announce(kind: Kind, request: &Received, announced: &mut Coded) -> Reply {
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
        _ if kind == Kind::EncryptedSpeaker => return Reply::status(400),
        _ => Encryption::None,
    };
    *announced = (encryption, format);
    Reply::ok()
}

/// What a SETUP is answered on a connection another sender took over from,
/// which hears it only if it wasn't closed yet: the session isn't there.
const NO_SESSION: u16 = 454;

/// Buffered sound's stream type, and the bytes of it said to be held, as a
/// HomePod says.
const BUFFERED: u64 = 103;
const BUFFER_SIZE: u64 = 8 * 1024 * 1024;

impl<K: Keeper> Serving<K> {
    /// Have the session be the one of the control connection `on`, and look
    /// up what `ask` asks of the owner. None if the connection was let go
    /// of.
    fn begin<T>(&self, on: &Control, ask: impl FnOnce(&K::Owner) -> T) -> Option<T> {
        self.keeper.with(|core| {
            let is_in = core.begin(on.number, &self.site.connections);
            is_in.then(|| ask(&core.owner))
        })
    }

    /// AirPlay 1's SETUP of the sound that ANNOUNCE said: the sender's ports
    /// in the Transport header, ours in the answer's.
    fn setup_v1(&self, request: &Received, on: &Control) -> Reply {
        let transport = request.header("Transport").unwrap_or_default();
        let resends = transport
            .split(';')
            .filter_map(|part| part.split_once('='))
            .find(|(name, _)| *name == "control_port")
            .and_then(|(_, port)| port.parse::<u16>().ok());
        let Some(latency) = self.begin(on, Owner::audio_latency) else {
            return Reply::status(NO_SESSION);
        };
        let Ok((data, control)) = self.take_sound(on.announced, resends, on) else {
            return Reply::status(500);
        };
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
    /// clock and gives an event connection; then the stream's: the queue's,
    /// or the ports sound goes to.
    fn setup(&self, request: &Received, on: &Control) -> Reply {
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
            return self.setup_queue();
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
            if self.begin(on, |_| ()).is_none() {
                return Reply::status(NO_SESSION);
            }
            if unsigned(stream.get("type")) == Some(BUFFERED) {
                let Ok(data) = self.take_buffered(encryption, on) else {
                    return Reply::status(500);
                };
                let mut answer = Dictionary::new();
                answer.insert("type".into(), int(BUFFERED));
                answer.insert("dataPort".into(), int(data.into()));
                answer.insert("audioBufferSize".into(), int(BUFFER_SIZE));
                return streams(answer);
            }
            let resends = port(stream, "controlPort");
            let Ok((data, control)) = self.take_sound((encryption, format), resends, on) else {
                return Reply::status(500);
            };
            let mut answer = Dictionary::new();
            answer.insert("type".into(), int(0x60));
            answer.insert("dataPort".into(), int(data.into()));
            answer.insert("controlPort".into(), int(control.into()));
            return streams(answer);
        }
        let Some(gives_events) = self.begin(on, Owner::gives_events) else {
            return Reply::status(NO_SESSION);
        };
        if let Some(port) = port(&body, "timingPort") {
            let at = SocketAddr::new(on.sender, port);
            let answer = ask_clock(at);
            self.heard_in(on.number, Heard::Clock { at, answer });
        }
        let mut answer = Dictionary::new();
        // Encrypted once paired; the AirPlay 1 TV's plain, as it doesn't pair.
        let keys = match (&on.secret, self.site.kind) {
            (Some(secret), _) => Some(Some(channel::events(secret).swapped())),
            (None, kind) if kind.old_tv() => Some(None),
            (None, _) => None,
        };
        if let Some(keys) = keys
            && gives_events
            && let Ok(port) = self.talk_back(keys, on)
        {
            answer.insert("eventPort".into(), int(port.into()));
        }
        answer.insert("timingPort".into(), int(0));
        Reply::ok().plist(answer)
    }

    /// SETUP of the remote-control stream: taken by a TV that takes it, with
    /// an id; by an AirPlay 1 TV, with none; refused by others.
    fn setup_queue(&self) -> Reply {
        let kind = self.site.kind;
        if kind.old_tv() {
            return Reply::ok().plist(Dictionary::new());
        }
        let takes = || self.keeper.with(|core| core.owner.takes_queue());
        if !matches!(kind, Kind::Tv(_)) || !takes() {
            return Reply::status(400);
        }
        let mut answer = Dictionary::new();
        answer.insert("type".into(), int(130));
        answer.insert("streamID".into(), int(1));
        streams(answer)
    }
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

impl<O: Owner> Core<O> {
    /// What a TV is told without the queue: what to play with `/play`, driven
    /// with `/rate`, `/scrub` and `/stop`, and asked what it's doing with
    /// `/playback-info`.
    fn told(&mut self, request: &Received) -> Reply {
        let told = match (request.method.as_str(), request.path()) {
            ("POST", "/play") => {
                let body = request.dictionary();
                let url = body.get("Content-Location").and_then(Value::as_string);
                let real = |key: &str| body.get(key).and_then(Value::as_real);
                // An Apple TV 3 goes by the share of the length alone, and
                // starts at the start without it.
                let start = if self.kind.old_tv() {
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
                return match self.owner.playback_info() {
                    Ok(playback) => Reply::ok().plist(playback),
                    Err(status) => Reply::status(status),
                };
            }
            _ => return Reply::status(404),
        };
        self.owner.heard(Heard::Told(told));
        Reply::ok()
    }

    /// A command on the remote-control stream of the session numbered
    /// `number`: what to play and how, and what it's doing, which it answers
    /// on the event connection.
    fn command(&mut self, request: &Received, number: u64) -> Next {
        let Some(command) = command_in(&request.body) else {
            return Reply::status(400).into();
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
        let info = self.owner.command(command, told);
        let events = self.events().filter(|_| self.is_in(number));
        let (Some(info), Some(events)) = (info, events) else {
            return Reply::ok().into();
        };
        let mut answer = Dictionary::new();
        answer.insert("type".into(), "playbackInfo".into());
        answer.insert("kind".into(), "response".into());
        if let Some(id) = id {
            answer.insert("messageID".into(), id);
        }
        answer.insert("info".into(), Value::Dictionary(info));
        Next::Say(events, answer)
    }
}

/// How long the sender's clock has to answer, on another computer: here,
/// one that isn't there refuses the question at once.
const CLOCK_ANSWERS_IN: Duration = Duration::from_secs(2);

/// Asks the clock of a sender for its time. [`Heard::Clock`] gives the address
/// `at`. The clock answers as long as the session runs.
///
/// This waits up to 2 seconds, so do not hold the core while you call it.
/// Returns the time of the request and the bytes of the answer, or `None` if
/// there was no answer.
pub fn ask_clock(at: SocketAddr) -> Option<(u64, Vec<u8>)> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Connected, a port nothing's at refuses the question, not leaves it.
    socket.connect(at).ok()?;
    socket.set_read_timeout(Some(CLOCK_ANSWERS_IN)).ok()?;
    let sent = rtp::ntp_now();
    socket.send(&receiver::timing_request(1, sent)).ok()?;
    let mut answer = [0; 64];
    let n = socket.recv(&mut answer).ok()?;
    Some((sent, answer[..n].to_vec()))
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

impl<K: Keeper> Serving<K> {
    /// Listen for the event connection, encrypted with `keys` or plain; once
    /// the sender's on it, say something, then what it's given to, telling
    /// the status of the sender's answers, until either side closes it.
    fn talk_back(&self, keys: Option<Keys>, on: &Control) -> io::Result<u16> {
        let events = Events::new();
        let (serving, hearing) = (self.clone(), events.clone());
        let serve = move |taken: Taken| serving.hear_events(taken, keys, &hearing);
        let connections = Arc::clone(&events.connections);
        let listening = self.listen(on.here, "airplay events", connections, serve)?;
        let port = listening.address().port();
        let talking = Talking {
            events,
            _listening: listening,
        };
        // In place of the one it had before, which is over.
        self.keeper
            .with(|core| core.in_session(on.number, |session| session.talking = Some(talking)));
        Ok(port)
    }

    /// Hear what the sender answers on the event connection `events`, which
    /// it opened as `taken`.
    fn hear_events(&self, taken: Taken, keys: Option<Keys>, events: &Events) {
        let heard_on = |heard| self.keeper.with(|core| core.heard_on(events, heard));
        self.keeper.taking_events();
        let (Ok(reading), Ok(writing)) = (taken.stream.try_clone(), taken.stream.try_clone())
        else {
            return;
        };
        let (mut reading, writing): (Box<dyn Read>, Writing) = match keys {
            Some(keys) => (
                Box::new(Sealed::new(reading, keys)),
                Box::new(Sealed::new(writing, keys)),
            ),
            None => (Box::new(reading), Box::new(writing)),
        };
        if !events.open(writing) {
            return;
        }
        // Its answers, in turn: the first to saying nothing.
        let mut reader = Reader::default();
        let mut first = true;
        while let Ok(Some(answer)) = reader.read(&mut reading) {
            let status = answer.status();
            if !heard_on(Heard::EventAnswer { status, first }) {
                break;
            }
            first = false;
        }
        events.end();
        drop(taken);
        heard_on(Heard::EventsClosed);
    }

    /// Take sound, `coded` so, on a data port and a control port, which it
    /// gives; `resends` is the port where the sender takes requests to send
    /// packets again.
    fn take_sound(
        &self,
        (encryption, format): Coded,
        resends: Option<u16>,
        on: &Control,
    ) -> io::Result<(u16, u16)> {
        let number = on.number;
        let data = UdpSocket::bind((on.here, 0))?;
        let control = UdpSocket::bind((on.here, 0))?;
        let ports = (data.local_addr()?.port(), control.local_addr()?.port());
        let resends = match resends {
            Some(port) => Some((SocketAddr::new(on.sender, port), control.try_clone()?)),
            None => None,
        };
        let data = self.take_packets(data, number, move |packet, at| {
            let (timestamp, packet) = open(packet, &encryption, format, at)?;
            Some(Heard::Sound { timestamp, packet })
        })?;
        let control = self.take_packets(control, number, move |packet, at| {
            if let Some(sync) = receiver::sync(packet) {
                return Some(Heard::Sync(sync));
            }
            let original = receiver::resent(packet)?;
            let (_, packet) = open(original, &encryption, format, at)?;
            Some(Heard::Resent(packet.seq))
        })?;
        self.keeper.with(|core| {
            core.in_session(number, |session| {
                if resends.is_some() {
                    session.resends = resends;
                }
                session.sound.extend([data, control]);
            })
        });
        Ok(ports)
    }

    /// Take the packets that come to `socket` for the session numbered
    /// `number`, telling what `heard` makes of each with when it came, till
    /// what it gives is dropped.
    fn take_packets(
        &self,
        socket: UdpSocket,
        number: u64,
        heard: impl Fn(&[u8], Instant) -> Option<Heard> + Send + 'static,
    ) -> io::Result<Sound> {
        let (mut packets, stopper) = Packets::new(socket)?;
        let serving = self.clone();
        let taking = move || {
            // Room for a packet of 24-bit stereo, which is past a usual MTU.
            let mut buffer = [0; 4096];
            while let Some((length, _)) = packets.take(&mut buffer) {
                let at = serving.site.clock.now();
                if let Some(heard) = heard(&buffer[..length], at)
                    && !serving.heard_sound(number, heard)
                {
                    break;
                }
            }
        };
        thread::Builder::new()
            .name("airplay sound".into())
            .spawn(taking)?;
        Ok(Sound::Packets(stopper))
    }

    /// As `heard_in`, of what comes to the ports for sound, which waits till
    /// the keeper takes it.
    fn heard_sound(&self, number: u64, heard: Heard) -> bool {
        if matches!(heard, Heard::Sound { .. }) {
            self.keeper.taking_sound();
        }
        self.heard_in(number, heard)
    }

    /// Take buffered sound on a TCP port, which it gives: one connection,
    /// each packet after its length, in the format its SSRC names.
    fn take_buffered(&self, encryption: Encryption, on: &Control) -> io::Result<u16> {
        let (serving, number) = (self.clone(), on.number);
        let serve = move |taken: Taken| {
            let mut stream: &TcpStream = &taken.stream;
            while let Some(packet) = framed(&mut stream) {
                let at = serving.site.clock.now();
                let heard = match receiver::buffered(&packet) {
                    Some((_, _, ssrc)) if Format::from_buffered_ssrc(ssrc).is_none() => {
                        Some(Heard::Unnamed(ssrc))
                    }
                    _ => open_buffered(&packet, &encryption, at)
                        .map(|(timestamp, packet)| Heard::Sound { timestamp, packet }),
                };
                if let Some(heard) = heard
                    && !serving.heard_sound(number, heard)
                {
                    break;
                }
            }
        };
        let connections = Connections::new(ONE);
        let listening = self.listen(on.here, "airplay buffered sound", connections, serve)?;
        let port = listening.address().port();
        self.keeper.with(|core| {
            core.in_session(number, |session| {
                session.sound.push(Sound::Buffered {
                    _listening: listening,
                });
            })
        });
        Ok(port)
    }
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
