//! A pretend receiver on this computer, for tests: a TV that pairs with a
//! PIN or has a password, an AirPlay 1 TV open to everyone, asking for the
//! code it shows or with a password, an AirPlay 2 speaker open to
//! everyone, or an AirPlay 1 speaker, plain or encrypted. It's a receiver
//! (`crate::receiver`) that keeps every request, and turns the sound it's
//! sent back into samples, each packet with when it came on a clock it's
//! given. The TV queues what it's told to play on a remote-control stream,
//! as tvOS does, or, refusing the stream, is told with `/play`, as the
//! AirPlay 1 TV always is. The AirPlay 2 speaker keeps a PTP clock, which
//! it says, once told its peers, to the port a test names.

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
    /// An AirPlay 2 speaker told what plays as MediaRemote does (features
    /// bit 50), as a HomePod: otherwise as `Speaker`.
    HomePod,
    /// An AirPlay 1 speaker: no pairing, unencrypted sound.
    OldSpeaker,
    /// An AirPlay 1 speaker that takes sound only encrypted, and doesn't say
    /// its features, as the first AirPort Express: the key comes wrapped
    /// with the fakes' own RSA key, which senders here know them by, rather
    /// than the AirPort's.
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

/// What it was told to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub url: String,
    /// Where it starts, in seconds.
    pub start: f64,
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
    /// Audio packets by RTP time, each as it first came.
    pub packets: BTreeMap<u32, Packet>,
    /// The sequence numbers of packets that came again unasked, whole.
    pub repeated: Vec<u16>,
    /// The sequence numbers of packets sent again.
    pub resent: Vec<u16>,
    /// The SSRCs of buffered packets dropped, as they name no format.
    pub unnamed: Vec<u32>,
    /// What it was told plays, in order.
    pub shown: Vec<Shown>,
    /// The content types it turns what plays down in, with 500, as some
    /// speakers do: told by SET_PARAMETER, or as MediaRemote does, in a
    /// property list.
    pub refuse_shown: Vec<&'static str>,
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
    /// The formats it turns down a stream in (`415`), though it may list
    /// them: in its ANNOUNCE (AirPlay 1) or its SETUP (AirPlay 2).
    pub refuse_formats: Vec<Format>,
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
    /// Whether sound that comes is held untaken while it's set: buffered, it
    /// reads no more of it then.
    pub sound_held: bool,
    /// Its queue: each item's id, and where it starts. The first plays.
    queue: Vec<(String, f64)>,
    /// Where those it's told are its PTP peers follow its clock, here:
    /// none, and it says its time to nobody.
    pub ptp_port: Option<u16>,
    /// Whether its PTP clock says nothing, though it's told its peers.
    pub ptp_silent: bool,
    /// The peers SETPEERS or SETPEERSX named, by address, in order.
    pub peers: Vec<IpAddr>,
    /// The priorities of the Announces its clock heard, as a follower
    /// wakes it with.
    pub woken: Vec<u8>,
    /// Whether it went off the network, which lets go of answers held.
    gone: bool,
}

impl State {
    /// The samples it was sent, in order, interleaved, from -1 to 1.
    pub fn samples(&self) -> Vec<f32> {
        self.packets
            .values()
            .flat_map(|packet| packet.samples.iter().copied())
            .collect()
    }

    /// Say these of what plays are loaded, each a start and a duration in
    /// seconds.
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

    /// List the formats of `audioFormat` bits `formats` for realtime sound
    /// in `GET /info`, as Shairport Sync does.
    pub fn list_formats(&mut self, formats: u64) {
        self.list("audioStream", formats);
    }

    /// List them for buffered sound, as a HomePod does.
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

    /// The requests with this method and path, query aside.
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

/// The clock the fake keeps as PTP's master: its identity, and its time.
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
    fn told_peers(&self, request: &Received) {
        let peers = peers_in(request);
        let port = {
            let mut state = self.state();
            state.peers.clone_from(&peers);
            state.ptp_port.filter(|_| !state.ptp_silent)
        };
        let mut peers = peers;
        peers.dedup();
        if let Some(port) = port {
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
                        let peers = matches!(request.method.as_str(), "SETPEERS" | "SETPEERSX");
                        state.requests.push(request.clone());
                        if peers {
                            drop(state);
                            self.told_peers(&request);
                        }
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

pub struct FakeReceiver {
    address: SocketAddr,
    kind: Kind,
    receiver: Receiver,
    fake: Arc<Fake>,
}

impl FakeReceiver {
    pub fn start(kind: Kind) -> Self {
        Self::start_by(kind, Clock::system())
    }

    /// As `start`, when each packet comes read off `clock`: a test's, as
    /// it steps it.
    pub fn start_by(kind: Kind, clock: Clock) -> Self {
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

    /// The receiver as a browser finds it.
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

    /// Its state, to look at or change: changed, those waiting for it
    /// (`wait_for`) look again.
    pub fn state(&self) -> Changing<'_, State> {
        self.fake.state()
    }

    /// The ids of the senders paired with its PIN.
    pub fn paired(&self) -> Vec<String> {
        let paired = self.receiver.paired();
        paired.into_iter().map(|paired| paired.id).collect()
    }

    /// Ask the sender for packets again, as a receiver missing them does.
    pub fn ask_again(&self, first: u16, count: u16) {
        self.receiver
            .ask_again(first, count)
            .expect("a resend request sent");
    }

    /// Go off the network: every connection closed, and no more taken.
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

    /// Where its PTP clock says its time from: where a follower's
    /// Announces go.
    pub fn ptp_port(&self) -> u16 {
        self.fake
            .master
            .socket
            .local_addr()
            .map_or(0, |at| at.port())
    }

    /// The time on its PTP clock at `at`, on its own, in nanoseconds.
    pub fn master_time_at(&self, at: Instant) -> u128 {
        self.fake.master.time_at(at)
    }

    /// Show another code, as the TV asking for it does after a while: the
    /// one it asks for, and pairs with, from now on.
    pub fn show_code(&self, code: &str) {
        self.receiver.show_code(code);
    }

    /// Ask for `password` from now on, as a TV whose password is changed.
    pub fn change_password(&self, password: &str) {
        self.receiver.change_password(password);
    }

    /// Say `command` on the event connection, once the sender's on it.
    pub fn say(&self, command: Dictionary) {
        self.receiver.say(command);
    }

    /// End the session, as a receiver does by closing the event connection.
    pub fn end_session(&self) {
        self.receiver.end_session();
    }

    /// Whether the sender's clock answers, as it does while the session's
    /// threads run; not once nothing's there to.
    pub fn tells_the_time(&self) -> bool {
        self.receiver.tells_the_time()
    }

    /// Ask the sender for `command`, as `pause`, as a speaker's own
    /// buttons do, by DACP: at its remote control at `port` here, as the
    /// sender's last SETUP named it, with the token that SETUP gave. What
    /// it answers.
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

    /// Wait for `done` to be true of its state, however long that takes:
    /// true once it is.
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
