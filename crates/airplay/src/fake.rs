//! A receiver for tests, which runs in the same process.
//!
//! It is a [`Receiver`] that can act as different
//! kinds of TVs and speakers. It keeps every request, and decodes the sound
//! that it gets into samples. A test can look at its state, and change how it
//! behaves.
//!
//! The TV accepts a queue on a remote-control stream, as tvOS does. A test can
//! also make it refuse the stream, and then the sender uses `/play`. The
//! AirPlay 2 speaker has a PTP clock.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::lock;
use network::sync::{Changing, Watched};
use plist::{Dictionary, Value};

use crate::codec::Format;
use crate::device::{Device, Record};
use crate::property_list;
use crate::ptp::{self, ClockId};
use crate::receiver::{
    self, Config, Delivery, Heard, Identity, Owner, Receiver, Start, Told, queue_info, ready,
};
pub use crate::receiver::{Packet, Received, Shown};

/// The kind of receiver to imitate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An Apple TV that needs pairing with the PIN `pin` once.
    Tv { pin: &'static str },
    /// An AirPlay 1 TV that is open to everyone, such as an Apple TV 3.
    ///
    /// It accepts a session of AirPlay 2 without pairing or encryption. It
    /// does not answer on a remote-control stream, so the sender must use
    /// `/play`. It always reports that its buffer is empty.
    OldTv,
    /// An AirPlay 1 TV that asks for the code `code`, such as an Apple TV 3
    /// with the setting Onscreen Code.
    ///
    /// It accepts the code for pairing, and also asks for it with HTTP Digest
    /// once on each connection. A test can change the code with
    /// [`show_code`](FakeReceiver::show_code).
    CodeTv { code: &'static str },
    /// An AirPlay 1 TV with the password `password`, such as an Apple TV 3
    /// with the setting Require Password.
    ///
    /// It asks for the password with HTTP Digest once on each connection, and
    /// has no pairing. A test can change the password with
    /// [`change_password`](FakeReceiver::change_password).
    PasswordTv { password: &'static str },
    /// An Apple TV with the password `password`, such as one with tvOS 27 and
    /// the setting Require Password.
    ///
    /// It accepts the password as the PIN of transient pairing. After that, it
    /// behaves like [`Tv`](Self::Tv). A test can change the password with
    /// [`change_password`](FakeReceiver::change_password).
    LockedTv { password: &'static str },
    /// An AirPlay 2 speaker that is open to everyone.
    Speaker,
    /// An AirPlay 2 speaker that accepts information about the media in one
    /// message, such as a HomePod. In all other ways, it behaves like
    /// [`Speaker`](Self::Speaker).
    HomePod,
    /// An AirPlay 1 speaker without pairing and without encryption.
    OldSpeaker,
    /// An AirPlay 1 speaker that accepts only encrypted sound, and does not
    /// announce its features, such as the first AirPort Express.
    ///
    /// It uses its own RSA key and not the key of the AirPort. A sender in a
    /// test recognizes it by that key.
    EncryptedSpeaker,
}

impl Kind {
    /// Whether it's an AirPlay 1 TV, which goes by the share of the length.
    fn old_tv(self) -> bool {
        matches!(
            self,
            Self::OldTv | Self::CodeTv { .. } | Self::PasswordTv { .. }
        )
    }

    /// The receiver it is, and the PIN, code or password it asks for.
    fn receiver(self) -> (receiver::Kind, &'static str) {
        use receiver::Access;
        match self {
            Self::Tv { pin } => (receiver::Kind::Tv(Access::Pin), pin),
            Self::LockedTv { password } => (receiver::Kind::Tv(Access::Password), password),
            Self::OldTv => (receiver::Kind::OldTv(Access::Open), ""),
            Self::CodeTv { code } => (receiver::Kind::OldTv(Access::Pin), code),
            Self::PasswordTv { password } => (receiver::Kind::OldTv(Access::Password), password),
            Self::Speaker | Self::HomePod => (receiver::Kind::Speaker, ""),
            Self::OldSpeaker => (receiver::Kind::OldSpeaker, ""),
            Self::EncryptedSpeaker => (receiver::Kind::EncryptedSpeaker, ""),
        }
    }
}

/// Where the fakes listen, so a sender here wraps keys for them with their
/// key.
static LISTENING: Mutex<Vec<SocketAddr>> = Mutex::new(Vec::new());

/// Whether a fake listens at `address`.
pub(crate) fn listens_at(address: SocketAddr) -> bool {
    lock(&LISTENING).contains(&address)
}

/// Media that the receiver got to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// The address of the media.
    pub url: String,
    /// The start position, in seconds.
    pub start: f64,
}

/// The state of the receiver, and everything that it got.
///
/// A test can set many of these fields to make the receiver behave like a
/// difficult device.
pub struct State {
    /// The requests, in order.
    pub requests: Vec<Received>,
    /// Whether the receiver showed its PIN.
    pub pin_shown: bool,
    /// The media to play, in order, from `/play` or from the queue.
    pub items: Vec<Item>,
    /// The playback rates that the sender set, in order.
    pub rates: Vec<f64>,
    /// The positions that the sender moved to, in order, in seconds.
    pub seeks: Vec<f64>,
    /// The number of status requests since the sender last sent media to play.
    pub asked: usize,
    /// The commands from the remote-control stream.
    pub commands: Vec<Dictionary>,
    /// Whether the receiver refuses a remote-control stream. The sender must
    /// then use `/play`.
    pub no_queue: bool,
    /// Whether SETUP gives no event connection. The sender then gets no
    /// answers to the commands on a remote-control stream.
    pub no_events: bool,
    /// The answer to `GET /info`, which a sender can request before pairing.
    /// `None` means the status 404.
    pub info: Option<Dictionary>,
    /// Whether the media never becomes ready, as if the receiver could not
    /// fetch it. The receiver reports no reason.
    pub never_ready: bool,
    /// The number of status requests before media in the queue is ready. The
    /// default is 0.
    ///
    /// If the sender pauses the media before it is ready, the receiver reports
    /// that it still loads. This ends when the sender sets a rate again, as on
    /// tvOS.
    pub ready_after: usize,
    /// Whether the item playing was set a rate since it was ready.
    rated_ready: bool,
    /// Whether the receiver answers `/playback-info` with the status 500, and
    /// does not play media from `/play`. This imitates tvOS 18 and later.
    pub refuse_playback_info: bool,
    /// The playback status, in the format of `/playback-info`. It is empty
    /// when nothing plays.
    pub playback: Dictionary,
    /// The duration of the media, in seconds.
    pub duration: f64,
    /// The volume in decibels.
    pub volume_db: f32,
    /// The delay that an AirPlay 1 receiver reports, in frames.
    pub audio_latency: u32,
    /// The packets of sound by their RTP time. If a packet came more than
    /// once, this is the first one.
    pub packets: BTreeMap<u32, Packet>,
    /// The sequence numbers of the packets that the sender repeated without a
    /// request.
    pub repeated: Vec<u16>,
    /// The sequence numbers of the packets that the sender sent again after a
    /// request.
    pub resent: Vec<u16>,
    /// The SSRC values of the buffered packets that the receiver dropped,
    /// because the value does not name a format.
    pub unnamed: Vec<u32>,
    /// The information about the media that the sender sent, in order.
    pub shown: Vec<Shown>,
    /// The content types of media information that the receiver refuses with
    /// the status 500, as some speakers do.
    pub refuse_shown: Vec<&'static str>,
    /// The sync packets. Each one has the RTP time without the latency, the
    /// NTP time, and the RTP time.
    pub syncs: Vec<(u32, u64, u32)>,
    /// The time when the receiver asked for the clock of the sender, and the
    /// answer.
    pub timing: Option<(u64, Vec<u8>)>,
    /// The status of the answer to the first message on the event connection.
    pub event_reply: Option<u16>,
    /// The number of commands on the event connection that the sender
    /// answered.
    pub said: usize,
    /// Whether the receiver refuses the feedback requests, as if it lost the
    /// session.
    pub refuse_feedback: bool,
    /// Whether the receiver refuses RECORD, as if it was busy with another
    /// sender.
    pub refuse_record: bool,
    /// The formats that the receiver refuses with the status 415, even if it
    /// lists them.
    pub refuse_formats: Vec<Format>,
    /// Whether the receiver refuses pairing, as a Mac does that accepts only
    /// the devices of its own user.
    pub refuse_pairing: bool,
    /// The path of the requests that the receiver does not answer. The answers
    /// are sent when this changes.
    pub held: Option<&'static str>,
    /// The path of the requests that get an answer without its last byte.
    pub cut: Option<&'static str>,
    /// The number of control connections that the receiver accepted.
    pub connections: usize,
    /// The number of control connections that the sender closed.
    pub closed: usize,
    /// Whether the sender closed the event connection.
    pub events_closed: bool,
    /// Whether the receiver delays the event connection. It accepts the
    /// connection when this becomes `false`.
    pub events_held: bool,
    /// Whether the receiver stops reading sound. It continues when this
    /// becomes `false`.
    pub sound_held: bool,
    /// Its queue: each item's id, and where it starts. The first plays.
    queue: Vec<(String, f64)>,
    /// The port on this computer where the followers of the PTP clock listen.
    /// With `None`, the clock sends its time to nobody.
    pub ptp_port: Option<u16>,
    /// Whether the PTP clock is silent.
    pub ptp_silent: bool,
    /// The addresses of the PTP peers that the sender named, in order.
    pub peers: Vec<IpAddr>,
    /// The priorities in the Announce messages that the PTP clock received. A
    /// follower sends them to wake the clock.
    pub woken: Vec<u8>,
    /// Whether it went off the network, which lets go of answers held.
    gone: bool,
}

impl State {
    /// Returns all samples in the order of their time, interleaved, from -1.0
    /// to 1.0.
    pub fn samples(&self) -> Vec<f32> {
        self.packets
            .values()
            .flat_map(|packet| packet.samples.iter().copied())
            .collect()
    }

    /// Reports that these parts of the media are loaded. Each range has a
    /// start and a duration, in seconds.
    pub fn loads(&mut self, ranges: &[(f64, f64)]) {
        let ranges = ranges.iter().map(|&(start, duration)| {
            let mut range = Dictionary::new();
            range.insert("start".into(), start.into());
            range.insert("duration".into(), duration.into());
            Value::Dictionary(range)
        });
        self.playback
            .insert("loadedTimeRanges".into(), Value::Array(ranges.collect()));
    }

    /// Lists `formats` for realtime sound in the answer to `GET /info`. The
    /// bits are those of `audioFormat`.
    pub fn list_formats(&mut self, formats: u64) {
        self.list("audioStream", formats);
    }

    /// Lists `formats` for buffered sound in the answer to `GET /info`. The
    /// bits are those of `audioFormat`.
    pub fn list_buffered(&mut self, formats: u64) {
        self.list("bufferStream", formats);
    }

    fn list(&mut self, stream: &str, formats: u64) {
        let mut info = self.info.take().unwrap_or_default();
        let mut supported = info
            .remove("supportedFormats")
            .and_then(Value::into_dictionary)
            .unwrap_or_default();
        supported.insert(stream.into(), Value::Integer(formats.into()));
        info.insert("supportedFormats".into(), Value::Dictionary(supported));
        self.info = Some(info);
    }

    /// Returns the requests with this method and this path. The query is
    /// ignored.
    pub fn requests(&self, method: &str, path: &str) -> Vec<&Received> {
        self.requests
            .iter()
            .filter(|request| request.method == method && request.path() == path)
            .collect()
    }
}

/// The fake's side of the receiver: what it hears, kept in its state, and
/// what it's doing, as its state says.
struct Fake {
    kind: Kind,
    state: Watched<State>,
    master: Master,
}

/// The identity of the PTP clock of the speaker.
pub const MASTER: ClockId = 0x0200_00FF_FE00_0002;
/// The master's time when the fake starts.
const MASTER_START: Duration = Duration::from_secs(1_000);

/// The fake's PTP clock: where it says its time from, and since when it
/// has kept it, on the fake's clock.
struct Master {
    socket: UdpSocket,
    clock: Clock,
    since: Instant,
}

impl Master {
    /// Its time at `at`, on the fake's clock, in nanoseconds.
    fn time_at(&self, at: Instant) -> u128 {
        (MASTER_START + at.saturating_duration_since(self.since)).as_nanos()
    }

    /// Say it's the master, and its time now, to `peers` at `port`.
    fn lead(&self, peers: &[IpAddr], port: u16) {
        let now = self.master_now();
        for peer in peers {
            let to = SocketAddr::new(*peer, port);
            let _ = self.socket.send_to(&ptp::announce(MASTER, 248, 1), to);
            let _ = self.socket.send_to(&ptp::follow_up(MASTER, now, 1), to);
        }
    }

    fn master_now(&self) -> u128 {
        self.time_at(self.clock.now())
    }
}

/// The peers a SETPEERS or SETPEERSX names, by address.
fn peers_in(request: &Received) -> Vec<IpAddr> {
    let Some(Value::Array(peers)) = property_list::read(&request.body) else {
        return Vec::new();
    };
    peers
        .iter()
        .filter_map(|peer| match peer {
            Value::String(address) => Some(address.as_str()),
            Value::Dictionary(peer) => peer.get("ID").and_then(Value::as_string),
            _ => None,
        })
        .filter_map(|address| address.parse().ok())
        .collect()
}

impl Fake {
    fn state(&self) -> Changing<'_, State> {
        self.state.lock()
    }

    /// Told its PTP peers: its clock says its time to them, unless it's
    /// silent or there's nowhere to.
    fn told_peers(&self, state: &mut State, request: &Received) {
        let mut peers = peers_in(request);
        state.peers.clone_from(&peers);
        peers.dedup();
        if let Some(port) = state.ptp_port.filter(|_| !state.ptp_silent) {
            self.master.lead(&peers, port);
        }
    }

    /// What it was told with `/play`, `/rate`, `/scrub` and `/stop`.
    fn told(&self, told: Told) {
        let mut state = self.state();
        match told {
            Told::Play { url, start, rate } => {
                let start = match start {
                    Start::Seconds(seconds) => seconds,
                    Start::Share(share) => share * state.duration,
                };
                state.items.push(Item { url, start });
                state.asked = 0;
                state.playback = ready(start, state.duration, rate);
                if self.kind.old_tv() {
                    // As an Apple TV 3 says, playing on.
                    let playback = &mut state.playback;
                    playback.insert("playbackBufferEmpty".into(), true.into());
                    playback.insert("playbackLikelyToKeepUp".into(), true.into());
                }
            }
            Told::Rate(rate) => {
                state.rates.push(rate);
                state.playback.insert("rate".into(), rate.into());
            }
            Told::Seek { to, .. } => {
                state.seeks.push(to);
                state.playback.insert("position".into(), to.into());
            }
            Told::Stop => state.playback = Dictionary::new(),
            Told::Queue { .. } | Told::Unqueue { .. } | Told::Asked => {}
        }
    }
}

impl Owner for Fake {
    fn heard(&self, heard: Heard) {
        match heard {
            Heard::Told(told) => self.told(told),
            Heard::ShowPin(_) => self.state().pin_shown = true,
            Heard::Paired(_) => {}
            heard => {
                let mut state = self.state();
                match heard {
                    Heard::Connected => state.connections += 1,
                    Heard::Closed => state.closed += 1,
                    Heard::Request(request) => {
                        if matches!(request.method.as_str(), "SETPEERS" | "SETPEERSX") {
                            self.told_peers(&mut state, &request);
                        }
                        state.requests.push(request);
                    }
                    Heard::Volume(db) => state.volume_db = db,
                    Heard::Clock { answer, .. } => {
                        if let Some(answer) = answer {
                            state.timing = Some(answer);
                        }
                    }
                    Heard::EventAnswer { status, first } => {
                        state.event_reply = Some(status);
                        if !first {
                            state.said += 1;
                        }
                    }
                    Heard::EventsClosed => state.events_closed = true,
                    Heard::Replaced => {
                        state.queue.clear();
                        state.playback = Dictionary::new();
                    }
                    Heard::Sound { timestamp, packet } => {
                        drop(state);
                        let held = |state: &State| state.sound_held && !state.gone;
                        let mut state = self.state.wait_until(|state| !held(state));
                        let seq = packet.seq;
                        let mut again = true;
                        state.packets.entry(timestamp).or_insert_with(|| {
                            again = false;
                            packet
                        });
                        if again {
                            state.repeated.push(seq);
                        }
                    }
                    Heard::Sync(sync) => state.syncs.push(sync),
                    Heard::Resent(seq) => state.resent.push(seq),
                    Heard::Unnamed(ssrc) => state.unnamed.push(ssrc),
                    Heard::Shown(shown) => state.shown.push(shown),
                    Heard::Told(_) | Heard::ShowPin(_) | Heard::Paired(_) => {}
                }
            }
        }
    }

    fn playback_info(&self) -> Result<Dictionary, u16> {
        let mut state = self.state();
        state.asked += 1;
        if state.refuse_playback_info {
            return Err(500);
        }
        Ok(state.playback.clone())
    }

    fn command(&self, command: Dictionary, told: Option<Told>) -> Option<Dictionary> {
        let mut state = self.state();
        state.commands.push(command);
        match told? {
            Told::Queue { uuid, url, start } => {
                state.items.push(Item { url, start });
                state.asked = 0;
                state.queue.push((uuid, start));
                if state.queue.len() == 1 {
                    state.playback = ready(start, state.duration, 0.0);
                    state.rated_ready = false;
                }
            }
            Told::Unqueue { uuid } => {
                let at = uuid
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
            Told::Rate(rate) => {
                state.rates.push(rate);
                state.playback.insert("rate".into(), rate.into());
                state.rated_ready |= state.asked >= state.ready_after;
            }
            // Only the item playing goes anywhere.
            Told::Seek { item, to } => {
                if item.as_ref() == state.queue.first().map(|(uuid, _)| uuid) {
                    state.seeks.push(to);
                    state.playback.insert("position".into(), to.into());
                }
            }
            Told::Asked => {
                state.asked += 1;
                let item = state.queue.first().map(|(uuid, _)| uuid.as_str());
                let ready = !state.never_ready && state.asked >= state.ready_after;
                return Some(queue_info(item, &state.playback, ready, state.rated_ready));
            }
            Told::Play { .. } | Told::Stop => {}
        }
        None
    }

    fn info(&self) -> Option<Dictionary> {
        self.state().info.clone()
    }

    fn volume_db(&self) -> f32 {
        self.state().volume_db
    }

    fn audio_latency(&self) -> u32 {
        self.state().audio_latency
    }

    fn refuses(&self, request: &Received) -> Option<u16> {
        let state = self.state();
        match (request.method.as_str(), request.path()) {
            ("POST", "/pair-pin-start" | "/pair-setup" | "/pair-verify")
                if state.refuse_pairing =>
            {
                Some(403)
            }
            ("POST", "/feedback") if state.refuse_feedback => Some(500),
            ("RECORD", _) if state.refuse_record => Some(453),
            ("SET_PARAMETER", _) | ("POST", "/command")
                if request
                    .header("Content-Type")
                    .is_some_and(|kind| state.refuse_shown.contains(&kind))
                    && !String::from_utf8_lossy(&request.body).starts_with("volume:") =>
            {
                Some(500)
            }
            ("ANNOUNCE" | "SETUP", _)
                if asked_format(request)
                    .is_some_and(|format| state.refuse_formats.contains(&format)) =>
            {
                Some(415)
            }
            _ => None,
        }
    }

    fn deliver(&self, request: &Received) -> Delivery {
        let path = request.path();
        let let_go = self
            .state
            .wait_until(|state| state.gone || state.held != Some(path));
        match let_go.cut == Some(path) {
            true => Delivery::Cut,
            false => Delivery::Whole,
        }
    }

    fn taking_events(&self) {
        drop(
            self.state
                .wait_until(|state| state.gone || !state.events_held),
        );
    }

    fn takes_queue(&self) -> bool {
        !self.state().no_queue
    }

    fn gives_events(&self) -> bool {
        !self.state().no_events
    }
}

/// The format a stream is asked for in: by its ANNOUNCE's `rtpmap`, or
/// its SETUP's `audioFormat`.
fn asked_format(request: &Received) -> Option<Format> {
    if request.method == "ANNOUNCE" {
        return Format::from_sdp(&String::from_utf8_lossy(&request.body));
    }
    let stream = request
        .dictionary()
        .get("streams")?
        .as_array()?
        .first()?
        .as_dictionary()?
        .get("audioFormat")?
        .as_unsigned_integer()?;
    Format::from_audio_format(stream)
}

/// A receiver for tests.
///
/// The receiver stops when this value is dropped.
pub struct FakeReceiver {
    address: SocketAddr,
    kind: Kind,
    receiver: Receiver,
    fake: Arc<Fake>,
}

impl FakeReceiver {
    /// Starts a receiver on this computer.
    ///
    /// # Panics
    ///
    /// Panics if the receiver cannot start.
    pub fn start(kind: Kind) -> Self {
        Self::start_with_clock(kind, Clock::system())
    }

    /// Starts a receiver in the same way as [`start`](Self::start), but
    /// measures the arrival time of packets with `clock`.
    ///
    /// # Panics
    ///
    /// Panics if the receiver cannot start.
    pub fn start_with_clock(kind: Kind, clock: Clock) -> Self {
        let master = Master {
            socket: UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for its clock"),
            since: clock.now(),
            clock: clock.clone(),
        };
        let fake = Arc::new(Fake {
            master,
            kind,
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
                repeated: Vec::new(),
                resent: Vec::new(),
                unnamed: Vec::new(),
                shown: Vec::new(),
                refuse_shown: Vec::new(),
                syncs: Vec::new(),
                timing: None,
                event_reply: None,
                said: 0,
                refuse_feedback: false,
                refuse_record: false,
                refuse_formats: Vec::new(),
                refuse_pairing: false,
                held: None,
                cut: None,
                connections: 0,
                closed: 0,
                events_closed: false,
                events_held: false,
                sound_held: false,
                queue: Vec::new(),
                ptp_port: None,
                ptp_silent: false,
                peers: Vec::new(),
                woken: Vec::new(),
                gone: false,
            }),
        });
        let hearing = Arc::clone(&fake);
        thread::spawn(move || {
            let mut buffer = [0; 128];
            while let Ok(n) = hearing.master.socket.recv(&mut buffer) {
                let mut state = hearing.state();
                if state.gone {
                    break;
                }
                if let Some((priority1, _)) = ptp::announced(&buffer[..n]) {
                    state.woken.push(priority1);
                }
            }
        });
        let (receiving, secret) = kind.receiver();
        let config = Config {
            kind: receiving,
            address: Ipv4Addr::LOCALHOST.into(),
            identity: Identity {
                id: id(kind).to_owned(),
                key: rand::random(),
                paired: Vec::new(),
            },
            secret: secret.to_owned(),
            clock,
        };
        let receiver = Receiver::start(config, Arc::clone(&fake) as Arc<dyn Owner>)
            .expect("a port for the fake");
        let address = receiver.address();
        lock(&LISTENING).push(address);
        Self {
            address,
            kind,
            receiver,
            fake,
        }
    }

    /// Returns the receiver as a [`Browser`](crate::Browser) finds it.
    ///
    /// # Panics
    ///
    /// Panics if the mDNS records of the receiver do not describe a device.
    pub fn device(&self) -> Device {
        let kind = self.kind;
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
        let (name, airplay, raop) = records(kind);
        let airplay = airplay.map(|txt| record(name.into(), &format!("deviceid={id} {txt}")));
        let raop = record(format!("{}@{name}", id.replace(':', "")), raop);
        Device::from_records(airplay.as_ref(), Some(&raop)).expect("the fake is a receiver")
    }

    /// Locks the state and returns it.
    ///
    /// When the lock is released, each thread that waits in
    /// [`wait_for`](Self::wait_for) looks at the state again.
    pub fn state(&self) -> Changing<'_, State> {
        self.fake.state()
    }

    /// Returns the ids of the senders that paired with the PIN.
    pub fn paired(&self) -> Vec<String> {
        let paired = self.receiver.paired();
        paired.into_iter().map(|paired| paired.id).collect()
    }

    /// Asks the sender to send `count` packets again, from the sequence number
    /// `first`.
    ///
    /// # Panics
    ///
    /// Panics if there is no stream of sound, or if the request cannot be sent.
    pub fn ask_again(&self, first: u16, count: u16) {
        self.receiver
            .ask_again(first, count)
            .expect("a resend request sent");
    }

    /// Removes the receiver from the network. It closes all connections and
    /// accepts no new ones.
    pub fn go_away(&self) {
        self.receiver.stop();
        // Answers held are let go of, to a connection closed.
        self.state().gone = true;
        // Its clock's thread wakes to see it.
        let master = &self.fake.master.socket;
        if let Ok(at) = master.local_addr() {
            let _ = master.send_to(&[], at);
        }
    }

    /// Returns the port from which the PTP clock sends its time. A follower
    /// sends its Announce messages there.
    pub fn ptp_port(&self) -> u16 {
        self.fake
            .master
            .socket
            .local_addr()
            .map_or(0, |at| at.port())
    }

    /// Returns the time of the PTP clock at the moment `at`, in nanoseconds.
    pub fn master_time_at(&self, at: Instant) -> u128 {
        self.fake.master.time_at(at)
    }

    /// Changes the code that the TV shows, asks for, and accepts for pairing.
    pub fn show_code(&self, code: &str) {
        self.receiver.show_code(code);
    }

    /// Changes the password.
    pub fn change_password(&self, password: &str) {
        self.receiver.change_password(password);
    }

    /// Sends `command` on the event connection, as soon as the sender is
    /// connected to it.
    pub fn say(&self, command: Dictionary) {
        self.receiver.say(command);
    }

    /// Ends the session. A receiver does this by closing the event connection.
    pub fn end_session(&self) {
        self.receiver.end_session();
    }

    /// Returns `true` if the clock of the sender answers. It answers as long
    /// as the session runs.
    pub fn has_clock(&self) -> bool {
        self.receiver.has_clock()
    }

    /// Sends `command`, such as `pause`, to the remote control of the sender
    /// at `port`, and returns the status of the answer.
    ///
    /// This imitates the buttons of a speaker that uses DACP, the
    /// remote-control protocol of AirPlay 1.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection fails.
    pub fn press(&self, port: u16, command: &str) -> std::io::Result<u16> {
        let (id, token) = {
            let state = self.state();
            let setup = state
                .requests
                .iter()
                .rev()
                .find(|request| request.method == "SETUP");
            let named = |header| {
                setup
                    .and_then(|setup| setup.header(header))
                    .map(str::to_owned)
            };
            (named("DACP-ID"), named("Active-Remote"))
        };
        let (Some(id), Some(token)) = (id, token) else {
            return Err(std::io::Error::other("no SETUP named a remote control"));
        };
        let mut stream = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        let request = format!(
            "GET /ctrl-int/1/{command} HTTP/1.1\r\nHost: iTunes_Ctrl_{id}\r\nActive-Remote: {token}\r\n\r\n"
        );
        std::io::Write::write_all(&mut stream, request.as_bytes())?;
        let answer = network::http::Message::read(&mut stream, false)?;
        answer
            .head
            .status()
            .ok_or_else(|| std::io::Error::other("an answer with no status"))
    }

    /// Waits until `done` returns `true` for the state.
    ///
    /// There is no time limit. The result is always `true`, so a test can pass
    /// it to `assert!`.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        self.fake.state.wait_until(done);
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
/// What a receiver of `kind` is called, and what it says of itself: in its
/// `_airplay._tcp` record past its id, if it has one, and in its
/// `_raop._tcp` record.
fn records(kind: Kind) -> (&'static str, Option<&'static str>, &'static str) {
    match kind {
        Kind::Tv { .. } => (
            "Fake TV",
            Some("features=0x4A7FDFD5,0x3C177FDE flags=0x644 model=AppleTV11,1"),
            "cn=0,1,2,3 et=0,3,5",
        ),
        Kind::LockedTv { .. } => (
            "Fake Locked TV",
            Some("features=0x4A7FDFD5,0x3C177FDE flags=0x4c4 model=AppleTV11,1"),
            "cn=0,1,2,3 et=0,3,5",
        ),
        Kind::OldTv => (
            "Fake Old TV",
            Some("features=0x5A7FFFF7,0xE flags=0x44 model=AppleTV3,1"),
            "cn=0,1,2,3 et=0,3,5",
        ),
        Kind::CodeTv { .. } => (
            "Fake Coded TV",
            Some("features=0x5A7FFFF7,0xE flags=0x4c model=AppleTV3,1 pin=1"),
            "cn=0,1,2,3 et=0,3,5 sf=0x4c",
        ),
        Kind::PasswordTv { .. } => (
            "Fake Password TV",
            Some("features=0x5A7FFFF7,0xE flags=0xc4 model=AppleTV3,1 pw=1"),
            "cn=0,1,2,3 et=0,3,5 pw=true sf=0xc4",
        ),
        Kind::Speaker => (
            "Fake Speaker",
            Some("features=0x445F8A00,0x1C340 flags=0x4 model=Speaker1,1"),
            "cn=0,1,2,3 et=0,3,5 md=0,1,2",
        ),
        Kind::HomePod => (
            "Fake HomePod",
            Some("features=0x4A7FCA00,0xBC354BD0 flags=0x4 model=AudioAccessory5,1"),
            "cn=0,1,2,3 et=0,3,5 md=0,1,2",
        ),
        Kind::OldSpeaker => (
            "Fake Old Speaker",
            None,
            "ft=0x200 sf=0x0 am=AirPort10,115 cn=0,1 et=0,4 md=0,1,2",
        ),
        Kind::EncryptedSpeaker => (
            "Fake AirPort",
            None,
            "txtvers=1 ch=2 cn=0,1 et=1 sr=44100 ss=16 tp=UDP am=AirPort4,107",
        ),
    }
}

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
        Kind::HomePod => "02:00:00:00:00:09",
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
