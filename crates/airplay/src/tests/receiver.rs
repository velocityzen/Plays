use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::{Arc, mpsc};

use network::clock::Clock;
use network::events::wait_for;
use network::mdns::Record;
use network::sync::Watched;

use super::*;
use crate::browser::{Browser, Found};
use crate::device::{Device, Pairing};
use crate::message::Reader;
use crate::{
    AudioStream, Credentials, Error, Event, PasswordPairing, PinPairing, Sender, VideoSession,
};

/// Where the tests' mDNS goes, which no device on the network hears.
const TESTS_PORT: u16 = 5455;

/// What an Apple TV says it is, an Apple TV 3, and a speaker.
const TV: (&str, &str) = ("AppleTV11,1", "0x4A7FDFD5,0x3C177FDE");
const OLD_TV: (&str, &str) = ("AppleTV3,1", "0x5A7FFFF7,0xE");
const SPEAKER: (&str, &str) = ("Speaker1,1", "0x445F8A00,0x1C340");

/// An owner that keeps what it hears and stores, and plays nothing.
#[derive(Default)]
struct Notes {
    heard: Vec<Heard>,
    stored: Vec<Identity>,
}

/// The state of a receiver of a test's.
struct Kept {
    core: Watched<Core<Notes>>,
    /// Held by a test, answers wait.
    answers: Mutex<()>,
    /// Goes with the last of the threads that reach the state.
    _reached: mpsc::Sender<()>,
}

impl Keeper for Kept {
    type Owner = Notes;

    fn with<T>(&self, act: impl FnOnce(&mut Core<Notes>) -> T) -> T {
        act(&mut self.core.lock())
    }

    fn deliver(&self, _: &Received) -> Delivery {
        drop(lock(&self.answers));
        Delivery::Whole
    }
}

impl Kept {
    /// What `find` finds first of what it heard.
    fn first<T>(&self, find: impl Fn(&Heard) -> Option<T>) -> Option<T> {
        self.with(|core| core.owner.heard.iter().find_map(find))
    }

    /// Whether it heard what `wanted` is true of.
    fn heard(&self, wanted: impl Fn(&Heard) -> bool) -> bool {
        self.with(|core| core.owner.heard.iter().any(wanted))
    }

    /// Once it's heard what `wanted` is true of, however long that takes.
    fn waits_to_hear(&self, wanted: impl Fn(&Heard) -> bool) {
        let heard = |core: &Core<Notes>| core.owner.heard.iter().any(&wanted);
        drop(self.core.wait_until(heard));
    }

    /// The PIN it was last asked to show.
    fn pin(&self) -> String {
        let pin = |heard: &Heard| match heard {
            Heard::ShowPin(pin) => Some(pin.clone()),
            _ => None,
        };
        let shown = self.with(|core| core.owner.heard.iter().rev().find_map(pin));
        shown.expect("a PIN shown")
    }

    /// The senders it paired.
    fn paired(&self) -> Vec<Paired> {
        self.with(|core| core.paired())
    }

    /// Whether the clock it was told of last answers.
    fn has_clock(&self) -> bool {
        let clock = |heard: &Heard| match heard {
            Heard::Clock { at, .. } => Some(*at),
            _ => None,
        };
        let at = self.with(|core| core.owner.heard.iter().rev().find_map(clock));
        at.and_then(ask_clock).is_some()
    }

    /// The number of the session.
    fn number(&self) -> u64 {
        let number = |core: &mut Core<Notes>| Some(core.session.as_ref()?.number);
        self.with(number).expect("a session")
    }

    /// The event connection of the session.
    fn events(&self) -> Events {
        self.with(|core| core.events()).expect("a session's events")
    }
}

impl Owner for Notes {
    fn heard(&mut self, heard: Heard) {
        self.heard.push(heard);
    }

    fn store(&mut self, identity: &Identity) {
        self.stored.push(identity.clone());
    }

    fn playback_info(&mut self) -> std::result::Result<Dictionary, u16> {
        Ok(Dictionary::new())
    }

    fn command(&mut self, _: Dictionary, told: Option<Told>) -> Option<Dictionary> {
        let asked = told == Some(Told::Asked);
        asked.then(|| queue_info(None, &Dictionary::new(), true, true))
    }
}

fn sender() -> Sender {
    Sender::new("Plays test")
}

fn start(kind: Kind, secret: &str) -> (Receiver<Kept>, Arc<Kept>) {
    start_as(kind, secret, Identity::new())
}

fn start_as(kind: Kind, secret: &str, identity: Identity) -> (Receiver<Kept>, Arc<Kept>) {
    start_at(Ipv4Addr::LOCALHOST.into(), kind, secret, identity)
}

fn start_at(
    address: IpAddr,
    kind: Kind,
    secret: &str,
    identity: Identity,
) -> (Receiver<Kept>, Arc<Kept>) {
    let (receiver, kept, _) = start_reached(address, kind, secret, identity);
    (receiver, kept)
}

/// As `start_at`, with what ends once no thread of the receiver reaches the
/// state, and nothing else does.
fn start_reached(
    address: IpAddr,
    kind: Kind,
    secret: &str,
    identity: Identity,
) -> (Receiver<Kept>, Arc<Kept>, mpsc::Receiver<()>) {
    let (reached, gone) = mpsc::channel();
    let kept = Arc::new(Kept {
        core: Watched::new(Core::new(kind, identity, secret, Notes::default())),
        answers: Mutex::default(),
        _reached: reached,
    });
    let config = Config {
        address,
        clock: Clock::system(),
    };
    let receiver = Receiver::start(config, Arc::clone(&kept)).unwrap();
    (receiver, kept, gone)
}

/// The receiver as a browser finds it, from what it announces, a `model`
/// saying `features`, on this computer.
fn device(receiver: &Receiver<Kept>, (model, features): (&str, &str)) -> Device {
    let at = receiver.address();
    let ip = match at.ip().is_unspecified() {
        true => Ipv4Addr::LOCALHOST.into(),
        false => at.ip(),
    };
    let record = |service: Service| Record {
        instance: service.instance,
        addresses: vec![ip],
        port: service.port,
        txt: service.txt.into_iter().collect::<HashMap<_, _>>(),
    };
    let mut services = receiver.services("Test TV", model, features);
    let raop = services.pop().map(record);
    let airplay = services.pop().map(record);
    Device::from_records(airplay.as_ref(), raop.as_ref()).expect("a receiver")
}

/// Pair with the PIN `receiver` shows.
fn pair(receiver: &Receiver<Kept>, kept: &Kept) -> Credentials {
    let pairing = PinPairing::start(&device(receiver, TV)).unwrap();
    pairing.finish(&kept.pin()).unwrap()
}

/// Whether a session with `credentials` is let in.
fn verifies(receiver: &Receiver<Kept>, credentials: &Credentials) -> crate::Result<()> {
    let (session, _events) =
        VideoSession::connect(&device(receiver, TV), Some(credentials), &sender())?;
    session.stop();
    Ok(())
}

/// Ask for `GET /info` on `stream`, and read the answer's status.
fn ask_info(stream: &mut TcpStream) -> Option<u16> {
    let request = b"GET /info HTTP/1.1\r\nContent-Length: 0\r\n\r\n";
    stream.write_all(request).ok()?;
    let answer = Reader::default().read(stream).ok()??;
    Some(answer.status())
}

/// Ask `request`, its first line and headers, with `body` on `stream`, and
/// read the answer: none once it's closed.
fn ask(stream: &mut TcpStream, request: &str, body: &str) -> Option<Message> {
    let request = format!("{request}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(request.as_bytes()).ok()?;
    Reader::default().read(stream).ok()?
}

/// A request of `uri` by `method`, with `body`, as it's read.
fn received(method: &str, uri: &str, body: Vec<u8>) -> Received {
    Received {
        method: method.into(),
        uri: uri.into(),
        headers: Vec::new(),
        body,
        sealed: false,
    }
}

/// The control connection numbered `number`, from this computer.
fn control(number: u64) -> Control {
    Control {
        number,
        here: Ipv4Addr::LOCALHOST.into(),
        sender: Ipv4Addr::LOCALHOST.into(),
        nonce: String::new(),
        let_in: false,
        verifying: Verifying::default(),
        announced: (Encryption::None, Format::PCM),
        secret: None,
    }
}

/// Announce sound in `format` on `stream`, as an AirPlay 1 sender does.
fn announce_in(stream: &mut TcpStream, format: Format) {
    let (rtpmap, fmtp) = format.sdp().unwrap();
    let sdp = format!("a=rtpmap:96 {rtpmap}\r\na=fmtp:96{fmtp}\r\n");
    let answer = ask(stream, "ANNOUNCE rtsp://127.0.0.1/1 RTSP/1.0", &sdp);
    assert_eq!(answer.map(|answer| answer.status()), Some(200));
}

/// Set up what's announced on `stream`: the port its sound goes to.
fn set_up(stream: &mut TcpStream) -> u16 {
    let setup = "SETUP rtsp://127.0.0.1/1 RTSP/1.0\r\nTransport: RTP/AVP/UDP;unicast;mode=record";
    let answer = ask(stream, setup, "").expect("an answer");
    let ports = answer.header("Transport").expect("its ports");
    let port = ports
        .split(';')
        .find_map(|part| part.strip_prefix("server_port="));
    port.expect("the port for sound").parse().unwrap()
}

/// Send the packet of PCM numbered `seq` to `port`.
fn send_sound(port: u16, seq: u16) {
    let mut packet = crate::rtp::audio_header(false, seq, 352, 7).to_vec();
    packet.extend(Format::PCM.encode(&[0.5; 4]));
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket
        .send_to(&packet, (Ipv4Addr::LOCALHOST, port))
        .unwrap();
}

/// The packet of sound `heard` is of.
fn sound(heard: &Heard) -> Option<&Packet> {
    match heard {
        Heard::Sound { packet, .. } => Some(packet),
        _ => None,
    }
}

/// A PIN of four digits, none of them as in `pin`.
fn other_than(pin: &str) -> String {
    let digit = |digit: char| char::from(b'0' + (digit as u8 - b'0' + 1) % 10);
    pin.chars().map(digit).collect()
}

/// An identity of its own: a MAC address set locally, for one device, and
/// a key no other has.
#[test]
fn a_new_identity_is_a_mac_address_of_no_ones() {
    let identities: Vec<_> = (0..32).map(|_| Identity::new()).collect();
    for identity in &identities {
        let bytes: Vec<u8> = identity
            .id
            .split(':')
            .map(|byte| u8::from_str_radix(byte, 16).unwrap())
            .collect();
        assert_eq!(bytes.len(), 6, "{}", identity.id);
        assert_eq!(bytes[0] & 0x03, 0x02, "set locally, for one device");
        assert_eq!(identity.id, identity.id.to_uppercase());
        assert!(identity.paired.is_empty());
    }
    let keys: std::collections::HashSet<_> = identities.iter().map(|one| one.key).collect();
    assert_eq!(keys.len(), identities.len());
}

/// A TV given no PIN shows one of four digits each time a sender pairs:
/// a new one, and pairs with the one it shows. The sender it paired with
/// is told of, kept, and let in after.
#[test]
fn a_tv_pairs_with_the_new_pin_it_shows_each_time() {
    let (receiver, kept) = start(Kind::Tv(Access::Pin), "");
    let device = device(&receiver, TV);
    assert_eq!(device.pairing(), Pairing::Pin);
    let first = {
        let _pairing = PinPairing::start(&device).unwrap();
        kept.pin()
    };
    assert_eq!(first.len(), 4);
    assert!(first.chars().all(|digit| digit.is_ascii_digit()), "{first}");
    // One in 10000 is the same again: never five times.
    let mut shown = Vec::new();
    let credentials = loop {
        let pairing = PinPairing::start(&device).unwrap();
        shown.push(kept.pin());
        if shown.last() != Some(&first) || shown.len() == 5 {
            break pairing.finish(&kept.pin()).unwrap();
        }
    };
    assert_ne!(shown.last(), Some(&first), "a new PIN each time");

    let paired = kept.paired();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].id, credentials.id());
    let told = Heard::Paired(paired[0].clone());
    assert!(kept.heard(|heard| format!("{heard:?}") == format!("{told:?}")));
    let (identity, stored) = kept.with(|core| (core.identity(), core.owner.stored.clone()));
    assert_eq!(identity.paired, paired);
    assert_eq!(stored, [identity], "stored with it");
    verifies(&receiver, &credentials).unwrap();
}

/// A PIN other than the one shown pairs nothing, and a session without
/// one is asked for it.
#[test]
fn a_tv_pairs_nothing_with_a_pin_it_did_not_show() {
    let (receiver, kept) = start(Kind::Tv(Access::Pin), "");
    let device = device(&receiver, TV);
    assert!(matches!(
        VideoSession::connect(&device, None, &sender()),
        Err(Error::NeedsPin)
    ));
    let pairing = PinPairing::start(&device).unwrap();
    let wrong = other_than(&kept.pin());
    assert!(matches!(pairing.finish(&wrong), Err(Error::Pairing(_))));
    assert!(kept.paired().is_empty());
    assert!(!kept.heard(|heard| matches!(heard, Heard::Paired(_))));
    assert!(kept.with(|core| core.owner.stored.is_empty()));
}

/// Started again with its identity, a receiver is the same to its
/// senders: one paired before is let in without pairing again. Started
/// with another key, or without those it paired, it's not the one they
/// paired with.
#[test]
fn a_tv_started_again_with_its_identity_lets_in_who_it_paired() {
    let identity = Identity::new();
    let (receiver, kept) = start_as(Kind::Tv(Access::Pin), "", identity.clone());
    let credentials = pair(&receiver, &kept);
    let public_key = receiver.public_key();
    let identity = Identity {
        paired: kept.paired(),
        ..identity
    };
    drop(receiver);

    let (again, kept) = start_as(Kind::Tv(Access::Pin), "", identity.clone());
    assert_eq!(again.public_key(), public_key);
    verifies(&again, &credentials).unwrap();
    assert!(!kept.heard(|heard| matches!(heard, Heard::ShowPin(_))));
    drop(again);

    let another_key = Identity {
        key: rand::random(),
        ..identity.clone()
    };
    let none_paired = Identity {
        paired: Vec::new(),
        ..identity
    };
    for identity in [another_key, none_paired] {
        let (receiver, _kept) = start_as(Kind::Tv(Access::Pin), "", identity);
        assert!(matches!(
            verifies(&receiver, &credentials),
            Err(Error::Forgotten(_))
        ));
    }
}

/// A sender forgotten must pair again; forgetting one never paired
/// changes nothing.
#[test]
fn a_sender_forgotten_must_pair_again() {
    let (receiver, kept) = start(Kind::Tv(Access::Pin), "");
    let one = pair(&receiver, &kept);
    let other = pair(&receiver, &kept);
    let forget = |id: &str| {
        kept.with(|core| {
            core.owner.stored.clear();
            core.forget(id);
            (core.identity(), core.owner.stored.clone())
        })
    };
    let (identity, stored) = forget("not paired");
    assert_eq!(identity.paired.len(), 2);
    assert_eq!(stored, [], "nothing to store");

    let (identity, stored) = forget(one.id());
    let ids: Vec<_> = identity.paired.iter().map(|paired| &paired.id).collect();
    assert_eq!(ids, [other.id()]);
    assert_eq!(stored, [identity]);
    assert!(matches!(
        verifies(&receiver, &one),
        Err(Error::Forgotten(_))
    ));
    verifies(&receiver, &other).unwrap();
}

/// A TV with a password pairs for a session with it, and with no other.
#[test]
fn a_tv_with_a_password_pairs_with_it_alone() {
    let (receiver, kept) = start(Kind::Tv(Access::Password), "aaa");
    let device = device(&receiver, TV);
    assert_eq!(device.pairing(), Pairing::Password);
    let pair = |password: &str| {
        PasswordPairing::start(&device).and_then(|pairing| pairing.finish(password))
    };
    let wrong = pair("bbb");
    assert!(
        matches!(&wrong, Err(Error::Pairing(why)) if why == "the password is wrong"),
        "{wrong:?}"
    );
    let credentials = pair("aaa").unwrap();
    verifies(&receiver, &credentials).unwrap();
    assert!(kept.paired().is_empty(), "nothing kept");
    assert!(!kept.heard(|heard| matches!(heard, Heard::ShowPin(_))));
}

/// An AirPlay 1 TV given no code shows a new one each time, pairs with
/// it, and asks for it by HTTP Digest.
#[test]
fn an_airplay_1_tv_asks_for_the_new_code_it_shows() {
    let (receiver, kept) = start(Kind::OldTv(Access::Pin), "");
    let device = device(&receiver, OLD_TV);
    assert_eq!(device.pairing(), Pairing::Pin);
    let pairing = PinPairing::start(&device).unwrap();
    let code = kept.pin();
    let credentials = pairing.finish(&code).unwrap();
    assert_eq!(credentials.code(), Some(code.as_str()));
    let (session, _events) = VideoSession::connect(&device, Some(&credentials), &sender()).unwrap();
    session.stop();

    let wrong = Credentials::from_text(&credentials.to_text().replace(&code, &other_than(&code)));
    let wrong = wrong.unwrap();
    assert!(VideoSession::connect(&device, Some(&wrong), &sender()).is_err());
}

/// A receiver on every address is reached at this computer's: a sender
/// pairs for a session, and what the session sets up, the event
/// connection and asking the sender's clock, goes where the sender is.
/// Dropped, it closes its connections and takes no more.
#[test]
fn a_receiver_on_every_address_plays_and_stops() {
    let (receiver, kept) = start_at(
        Ipv4Addr::UNSPECIFIED.into(),
        Kind::Tv(Access::Open),
        "",
        Identity::new(),
    );
    assert!(receiver.address().ip().is_unspecified());
    let device = device(&receiver, TV);
    assert_eq!(device.pairing(), Pairing::Transient);
    let (session, _events) = VideoSession::connect(&device, None, &sender()).unwrap();
    assert!(kept.has_clock());
    // Answered as the session goes on, not as it's set up.
    kept.waits_to_hear(|heard| {
        matches!(
            heard,
            Heard::Clock {
                answer: Some(_),
                ..
            }
        )
    });
    kept.waits_to_hear(|heard| matches!(heard, Heard::EventAnswer { first: true, .. }));
    session.stop();

    let here = (Ipv4Addr::LOCALHOST, receiver.address().port());
    let mut open = TcpStream::connect(here).unwrap();
    assert_eq!(ask_info(&mut open), Some(404));
    drop(receiver);
    assert_eq!(ask_info(&mut open), None, "closed");
    let refused = TcpStream::connect(here)
        .ok()
        .and_then(|mut late| ask_info(&mut late));
    assert_eq!(refused, None, "none taken");
}

/// A request it can't make sense of is answered with an error, and the
/// connection goes on.
#[test]
fn a_request_it_cannot_read_is_refused_and_the_connection_goes_on() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let mut stream = TcpStream::connect(receiver.address()).unwrap();
    stream
        .write_all(b"POST /command HTTP/1.1\r\nContent-Length: 4\r\n\r\njunk")
        .unwrap();
    let answer = Reader::default().read(&mut stream).unwrap().unwrap();
    assert_eq!(answer.status(), 400);
    assert_eq!(ask_info(&mut stream), Some(404), "the same connection");
    assert!(!kept.heard(|heard| matches!(heard, Heard::Closed)));
}

/// What isn't a request closes its connection, and only that one.
#[test]
fn a_connection_sending_what_is_not_a_request_is_closed_alone() {
    let (receiver, kept) = start(Kind::Speaker, "");
    let mut fine = TcpStream::connect(receiver.address()).unwrap();
    assert_eq!(ask_info(&mut fine), Some(404));

    let mut wrong = TcpStream::connect(receiver.address()).unwrap();
    wrong
        .write_all(b"POST /command HTTP/1.1\r\nContent-Length: 999999999999\r\n\r\n")
        .unwrap();
    assert_eq!(wrong.read(&mut [0; 64]).unwrap_or(0), 0, "closed");
    kept.waits_to_hear(|heard| matches!(heard, Heard::Closed));
    assert_eq!(ask_info(&mut fine), Some(404), "the other answered");
}

/// Announced, a TV is found by the browser as an Apple TV, on this
/// computer too, and paired with as found; once what's announced is
/// dropped, it's gone. On a test's port, it's at loopback alone.
#[test]
fn an_announced_tv_is_found_and_paired_with() {
    // Another run of the tests at once announces its own.
    let name = format!("PlayCast test {}", std::process::id());
    let identity = Identity::new();
    let (receiver, kept) = start_at(
        Ipv4Addr::UNSPECIFIED.into(),
        Kind::Tv(Access::Pin),
        "",
        identity.clone(),
    );
    let (_browser, mut found) = Browser::start_on(TESTS_PORT).unwrap();
    let announced = receiver.announce_on(TESTS_PORT, &name, TV.0, TV.1).unwrap();
    let ours = |news: &Found| matches!(news, Found::Added(device) if device.name == name);
    let Some(Found::Added(device)) = wait_for(&mut found, ours) else {
        panic!("found")
    };
    assert_eq!(device.model, TV.0);
    assert_eq!(device.pairing(), Pairing::Pin);
    let addresses = &device.addresses;
    assert!(
        addresses.iter().all(|at| at.ip().is_loopback()),
        "{addresses:?}"
    );
    assert_eq!(device.id, identity.id.replace(':', ""));
    let pairing = PinPairing::start(&device).unwrap();
    let credentials = pairing.finish(&kept.pin()).unwrap();
    assert_eq!(kept.paired()[0].id, credentials.id());

    drop(announced);
    let gone = |news: &Found| matches!(news, Found::Removed(device) if device.name == name);
    assert!(wait_for(&mut found, gone).is_some());
}

/// What mDNS can't carry is not announced: features too long for a TXT
/// record.
#[test]
fn a_receiver_saying_more_than_mdns_carries_is_not_announced() {
    let (receiver, _kept) = start(Kind::Speaker, "");
    let features = "0x1,".repeat(80);
    assert!(
        receiver
            .announce_on(TESTS_PORT, "Too Long", "Speaker1,1", &features)
            .is_err()
    );
}

/// Dropped while a session goes on, it ends every thread that waits on what
/// comes: for a connection, for sound, or for an answer; on one address, or
/// on every one. The sender hears that it's gone, and nothing of the session
/// is left in the state.
#[test]
fn dropped_it_ends_the_session_and_every_thread() {
    for address in [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED] {
        let (receiver, kept, gone) =
            start_reached(address.into(), Kind::Speaker, "", Identity::new());
        let device = device(&receiver, SPEAKER);
        let (stream, mut events) = AudioStream::connect(&device, None, &sender()).unwrap();
        kept.waits_to_hear(|heard| matches!(heard, Heard::EventAnswer { first: true, .. }));
        drop(receiver);
        assert_eq!(
            wait_for(&mut events, |event| *event == Event::Gone),
            Some(Event::Gone)
        );
        kept.with(|core| {
            assert!(core.session.is_none());
            assert!(core.events().is_none());
        });
        drop(kept);
        assert!(gone.recv().is_err(), "no thread reaches its state");
        stream.stop();
    }
}

/// Dropped while a request is answered, it does nothing more that's asked on
/// that connection, though it was read before.
#[test]
fn dropped_it_does_nothing_more_that_it_is_asked() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let late = lock(&kept.answers);
    let mut sender = TcpStream::connect(receiver.address()).unwrap();
    sender.write_all(b"OPTIONS * RTSP/1.0\r\n\r\n").unwrap();
    kept.waits_to_hear(|heard| matches!(heard, Heard::Request(_)));
    let serving = receiver.serving.clone();
    drop(receiver);
    let asked = received("SETUP", "rtsp://127.0.0.1/1", Vec::new());
    assert!(serving.reply(&asked, &mut control(1)).is_none());
    kept.with(|core| {
        assert!(core.session.is_none());
        let requests = core.owner.heard.iter();
        let requests = requests.filter(|heard| matches!(heard, Heard::Request(_)));
        assert_eq!(requests.count(), 1, "the one before");
    });
    drop(late);
}

/// One address keeps as many connections as it may, and one more is closed.
#[test]
fn one_address_opens_no_more_connections_than_its_share() {
    let (receiver, _kept) = start(Kind::Speaker, "");
    let connect = || TcpStream::connect(receiver.address()).unwrap();
    let mut open: Vec<_> = (0..LIMITS.from_one).map(|_| connect()).collect();
    for stream in &mut open {
        assert_eq!(ask_info(stream), Some(404));
    }
    assert_eq!(ask_info(&mut connect()), None, "one too many");
    drop(open);
    receiver.serving.site.connections.wait_for(0);
    assert_eq!(ask_info(&mut connect()), Some(404));
}

/// Keeps what's written to it for a test to read.
struct Written(mpsc::Sender<Vec<u8>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.send(bytes.to_vec()).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What's said before the sender is on the event connection waits, and
/// comes after the message that says nothing; what's said later comes at
/// once. Once the session's over, nothing is said, and no connection taken.
#[test]
fn what_is_said_waits_till_the_sender_is_on_the_event_connection() {
    let command = |kind: &str| Dictionary::from_iter([("type".to_owned(), Value::from(kind))]);
    let (sending, sent) = mpsc::channel();
    let events = Events::new();
    events.say(command("early"));
    events.say(command("next"));
    assert!(events.open(Box::new(Written(sending.clone()))));
    events.say(command("late"));
    events.end();
    events.say(command("over"));
    assert!(!events.open(Box::new(Written(sending))), "over");

    let sent: Vec<u8> = sent.into_iter().flatten().collect();
    let mut sent = io::Cursor::new(sent);
    let mut reader = Reader::default();
    let said: Vec<_> = iter::from_fn(|| reader.read(&mut sent).unwrap())
        .map(|message| {
            let cseq = message.header("CSeq").map(str::to_owned);
            let said = command_in(&message.body);
            let kind = said.and_then(|said| Some(said.get("type")?.as_string()?.to_owned()));
            (cseq.unwrap(), kind)
        })
        .collect();
    let said: Vec<_> = said
        .iter()
        .map(|(cseq, kind)| (cseq.as_str(), kind.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            ("1", None),
            ("2", Some("early")),
            ("3", Some("next")),
            ("4", Some("late"))
        ]
    );
}

/// Set up on `control` what `body` says, without pairing: what it's
/// answered.
fn set_up_as(control: &mut TcpStream, body: &str) -> Dictionary {
    let setup = "SETUP rtsp://127.0.0.1/1 RTSP/1.0";
    let answer = ask(control, setup, body).expect("an answer");
    let answer = property_list::read(&answer.body).and_then(Value::into_dictionary);
    answer.expect("what it set up")
}

/// Set up on `control` what a session needs: the port of its event
/// connection.
fn set_up_session(control: &mut TcpStream) -> u16 {
    let answer = set_up_as(control, "<plist><dict/></plist>");
    let port = unsigned(answer.get("eventPort"));
    port.expect("an event connection").try_into().unwrap()
}

/// A sender on the event connection at `port`, once it's said nothing to.
fn on_events(port: u16) -> TcpStream {
    let mut sender = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let nothing = Reader::default().read(&mut sender).unwrap();
    assert!(nothing.is_some_and(|message| message.body.is_empty()));
    sender
}

/// A session set up again by the same sender has another event connection.
/// The one before closes, which isn't said to be the session's that closed.
#[test]
fn a_session_set_up_again_has_another_event_connection() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let mut control = TcpStream::connect(receiver.address()).unwrap();
    let port = set_up_session(&mut control);
    let mut before = on_events(port);
    let first_events = kept.events();
    let port = set_up_session(&mut control);
    assert_eq!(before.read(&mut [0; 1]).unwrap(), 0, "closed");
    // As its thread says, once it finds it closed.
    let told = kept.with(|core| core.heard_on(&first_events, Heard::EventsClosed));
    assert!(!told);
    let mut now = on_events(port);
    now.write_all(b"RTSP/1.0 200 OK\r\nCSeq: 1\r\n\r\n")
        .unwrap();
    kept.waits_to_hear(|heard| matches!(heard, Heard::EventAnswer { first: true, .. }));
    let closed = |heard: &Heard| matches!(heard, Heard::EventsClosed | Heard::Replaced);
    assert!(!kept.heard(closed));
    drop(now);
    kept.waits_to_hear(|heard| matches!(heard, Heard::EventsClosed));
}

/// The connection that a session's buffered sound comes on closes as another
/// sender takes over.
#[test]
fn buffered_sound_stops_as_another_sender_takes_over() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let connect = |port| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let port = receiver.address().port();
    let (mut first, mut second) = (connect(port), connect(port));
    let buffered = "<plist><dict><key>streams</key><array><dict>\
                    <key>type</key><integer>103</integer>\
                    </dict></array></dict></plist>";
    let answer = set_up_as(&mut first, buffered);
    let streams = answer.get("streams").and_then(Value::as_array).unwrap();
    let port = streams[0].as_dictionary().unwrap().get("dataPort");
    let mut sound = connect(unsigned(port).unwrap().try_into().unwrap());
    // One that names no format comes through.
    let mut packet = vec![0, 14];
    packet.extend(crate::rtp::buffered_header(1, 0, 0));
    sound.write_all(&packet).unwrap();
    kept.waits_to_hear(|heard| matches!(heard, Heard::Unnamed(0)));
    set_up_session(&mut second);
    assert_eq!(sound.read(&mut [0; 1]).unwrap(), 0, "closed");
}

/// What's still heard in a session that's over isn't told, nor is what its
/// sender still asks done; nor is there anything left to say to it.
#[test]
fn what_comes_late_of_a_session_that_is_over_is_not_told() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let connect = || TcpStream::connect(receiver.address()).unwrap();
    let (mut first, mut second) = (connect(), connect());
    set_up_session(&mut first);
    let (before, events) = (kept.number(), kept.events());
    set_up_session(&mut second);
    assert!(matches!(*lock(&events.saying), Saying::Ended));
    let now = kept.number();
    assert_ne!(before, now);
    let serving = &receiver.serving;
    let heard = || Heard::EventAnswer {
        status: 200,
        first: false,
    };
    assert!(!serving.heard_in(before, heard()));
    assert!(serving.heard_in(now, heard()));
    let asked = received("OPTIONS", "*", Vec::new());
    assert!(serving.reply(&asked, &mut control(before)).is_none());
    assert!(serving.reply(&asked, &mut control(now)).is_some());
}

/// What a sender asks for with a command comes on its own event connection,
/// so one that set up no session isn't told on another's.
#[test]
fn a_command_is_answered_on_the_event_connection_of_its_own_session() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let mut sender = TcpStream::connect(receiver.address()).unwrap();
    set_up_session(&mut sender);
    let mut body = Vec::new();
    let command = Dictionary::from_iter([("type".to_owned(), Value::from("playbackInfo"))]);
    plist::to_writer_binary(&mut body, &command_body(command)).unwrap();
    let asked = received("POST", "/command", body);
    let own = kept.number();
    let says = |number| {
        let next = kept.with(|core| core.command(&asked, number));
        matches!(next, Next::Say(..))
    };
    assert!(says(own));
    assert!(!says(own + 1));
}

/// The event connection that a sender opens just as the session ends is
/// closed too.
#[test]
fn an_event_connection_that_comes_as_the_session_ends_is_closed() {
    let events = Events::new();
    let connections = Arc::clone(&events.connections);
    // Served till it's closed.
    let serve = |taken: Taken| {
        let _ = taken.stream.peek(&mut [0; 1]);
    };
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let timed = (Arc::clone(&connections), Clock::system());
    let listening = Listening::start(here, "events", timed, |_| true, serve).unwrap();
    let connect = || TcpStream::connect(listening.address()).unwrap();
    let mut before = connect();
    connections.wait_for(1);
    // As if something was being said.
    let saying = lock(&events.saying);
    let ending = thread::spawn({
        let events = events.clone();
        move || events.end()
    });
    assert_eq!(before.read(&mut [0; 1]).unwrap(), 0, "closed at once");
    connections.wait_for(0);
    let mut meanwhile = connect();
    connections.wait_for(1);
    drop(saying);
    ending.join().unwrap();
    assert_eq!(meanwhile.read(&mut [0; 1]).unwrap(), 0, "closed too");
}

/// A sender that doesn't read what it's told holds up only who tells it: the
/// state is still there for others, and the session can be ended, which ends
/// the telling too.
#[test]
fn a_sender_that_does_not_read_holds_up_only_who_tells_it() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let mut control = TcpStream::connect(receiver.address()).unwrap();
    let mut sender = on_events(set_up_session(&mut control));
    let events = kept.events();
    // More than the system holds for one that doesn't read.
    let much = Value::Data(vec![7; 64 << 20]);
    let much = Dictionary::from_iter([("much".to_owned(), much)]);
    let telling = thread::spawn({
        let events = events.clone();
        move || events.say(much)
    });
    // Its telling is under way.
    sender.read_exact(&mut [0; 1]).unwrap();
    assert_eq!(ask_info(&mut control), Some(404), "answered meanwhile");
    events.end();
    telling.join().unwrap();
}

/// With no sound set up, there's no one to ask for packets again.
#[test]
fn no_packets_are_asked_for_again_with_no_sound_set_up() {
    let (receiver, kept) = start(Kind::OldSpeaker, "");
    let ask_again = || kept.with(|core| core.ask_again(1, 2));
    assert!(ask_again().is_err());
    // Nor where the sender takes no requests to.
    let mut stream = TcpStream::connect(receiver.address()).unwrap();
    announce_in(&mut stream, Format::PCM);
    set_up(&mut stream);
    assert!(ask_again().is_err());
}

/// An AirPlay 1 sender's sound is taken as it announced it itself, though
/// another announced its own after it: which takes nothing over till it's
/// set up.
#[test]
fn sound_is_taken_as_its_own_sender_announced_it() {
    let (receiver, kept) = start(Kind::OldSpeaker, "");
    let mut first = TcpStream::connect(receiver.address()).unwrap();
    let mut second = TcpStream::connect(receiver.address()).unwrap();
    announce_in(&mut first, Format::PCM);
    announce_in(&mut second, Format::AAC_LC);
    send_sound(set_up(&mut first), 1);
    kept.waits_to_hear(|heard| sound(heard).is_some());
    let format = |heard: &Heard| sound(heard).map(|packet| packet.format);
    assert_eq!(kept.first(format), Some(Format::PCM));
}

/// An AirPlay 1 sender that sets up its sound takes over from the one
/// before: that one's connection is closed, the ports its sound went to
/// are let go of, and it can't take over again.
#[test]
fn an_airplay_1_sender_takes_over_from_the_one_before() {
    let (receiver, kept) = start(Kind::OldSpeaker, "");
    let mut first = TcpStream::connect(receiver.address()).unwrap();
    announce_in(&mut first, Format::PCM);
    let before = set_up(&mut first);
    let mut second = TcpStream::connect(receiver.address()).unwrap();
    announce_in(&mut second, Format::PCM);
    assert!(!kept.heard(|heard| matches!(heard, Heard::Replaced)));
    let after = set_up(&mut second);
    assert!(
        ask(&mut first, "OPTIONS * RTSP/1.0", "").is_none(),
        "closed"
    );
    assert!(kept.heard(|heard| matches!(heard, Heard::Replaced)));
    let begins = kept.with(|core| core.begin(1, &receiver.serving.site.connections));
    assert!(!begins, "closed, it takes nothing over");

    send_sound(before, 1);
    send_sound(after, 2);
    kept.waits_to_hear(|heard| sound(heard).is_some());
    let first = kept.first(|heard| sound(heard).map(|packet| packet.seq));
    assert_eq!(first, Some(2));
    let answer = ask(&mut second, "OPTIONS * RTSP/1.0", "").expect("goes on");
    assert_eq!(answer.status(), 200);
}

/// A sender that sets up a session with a TV takes over from the one
/// before, which hears it's gone. What the TV says goes to the sender that
/// took over, and the clock it asks is that one's.
#[test]
fn a_sender_takes_over_a_tv_from_the_one_before() {
    for (kind, model) in [
        (Kind::Tv(Access::Open), TV),
        (Kind::OldTv(Access::Open), OLD_TV),
    ] {
        let (receiver, kept) = start(kind, "");
        let device = device(&receiver, model);
        let connect = || VideoSession::connect(&device, None, &sender()).unwrap();
        let (mut first, mut first_events) = connect();
        kept.waits_to_hear(|heard| matches!(heard, Heard::EventAnswer { first: true, .. }));
        let before = kept.events();
        let (mut second, mut second_events) = connect();
        assert!(matches!(*lock(&before.saying), Saying::Ended), "{kind:?}");
        assert!(first.pause().is_err(), "{kind:?}: closed");
        assert_eq!(
            wait_for(&mut first_events, |event| *event == Event::Gone),
            Some(Event::Gone),
            "{kind:?}"
        );
        drop(first);
        second.pause().unwrap();
        assert!(kept.has_clock(), "{kind:?}: the second's");
        kept.events().say(Dictionary::new());
        kept.waits_to_hear(|heard| matches!(heard, Heard::EventAnswer { first: false, .. }));
        let replaced = |heard: &&Heard| matches!(heard, Heard::Replaced);
        let count = kept.with(|core| core.owner.heard.iter().filter(replaced).count());
        assert_eq!(count, 1);
        // Told as the second set up, and nothing of the first's after.
        assert!(!kept.heard(|heard| matches!(heard, Heard::EventsClosed)));

        kept.events().end();
        assert_eq!(
            wait_for(&mut second_events, |event| *event == Event::Gone),
            Some(Event::Gone),
            "{kind:?}"
        );
    }
}

/// A sender that sets up no session takes nothing over: one that asks
/// what the TV is, asks for a PIN, or is refused the format it wants.
#[test]
fn a_sender_that_sets_nothing_up_takes_nothing_over() {
    let (receiver, kept) = start(Kind::OldTv(Access::Open), "");
    let device = device(&receiver, OLD_TV);
    let (mut playing, _events) = VideoSession::connect(&device, None, &sender()).unwrap();
    let mut other = TcpStream::connect(receiver.address()).unwrap();
    assert_eq!(ask_info(&mut other), Some(404));
    let status = |answer: Option<Message>| answer.map(|answer| answer.status());
    let pin = ask(&mut other, "POST /pair-pin-start HTTP/1.1", "");
    assert_eq!(status(pin), Some(200));
    let unknown = "<plist><dict><key>streams</key><array><dict>\
                   <key>type</key><integer>96</integer>\
                   <key>audioFormat</key><integer>3</integer>\
                   </dict></array></dict></plist>";
    let refused = ask(&mut other, "SETUP rtsp://127.0.0.1/1 RTSP/1.0", unknown);
    assert_eq!(status(refused), Some(415));
    playing.pause().unwrap();
    assert!(!kept.heard(|heard| matches!(heard, Heard::Replaced)));
    playing.stop();
}

/// An AirPlay 1 speaker is announced on `_raop._tcp` alone, as the
/// AirPort Express is, saying how it takes sound: plain, and played to so;
/// or only encrypted, with RSA.
#[test]
fn an_airplay_1_speaker_is_announced_as_it_takes_sound() {
    for (kind, encryptions) in [
        (Kind::OldSpeaker, [0, 4].as_slice()),
        (Kind::EncryptedSpeaker, &[1]),
    ] {
        let (receiver, _kept) = start(kind, "");
        let services = receiver.services("Speaker", "AirPort10,115", "0x200");
        let kinds: Vec<_> = services
            .iter()
            .map(|service| service.kind.as_str())
            .collect();
        assert_eq!(kinds, ["_raop._tcp.local."], "{kind:?}");
        let device = device(&receiver, ("AirPort10,115", "0x200"));
        assert!(!device.airplay2(), "{kind:?}");
        assert_eq!(device.encryptions, encryptions);
    }

    let (receiver, kept) = start(Kind::OldSpeaker, "");
    let device = device(&receiver, ("AirPort10,115", "0x200"));
    let (mut stream, _events) = AudioStream::connect(&device, None, &sender()).unwrap();
    let packet = vec![7.0 / 32_768.0; crate::rtp::FRAMES_PER_PACKET * crate::rtp::CHANNELS];
    stream.write(&packet).unwrap();
    kept.waits_to_hear(|heard| sound(heard).is_some());
    let samples = |heard: &Heard| sound(heard).map(|packet| packet.samples.clone());
    assert_eq!(kept.first(samples), Some(packet));
    stream.stop();
}

/// Buffered sound's packets come each after its length, which counts its
/// own two bytes: one too short for that, or cut off, ends them.
#[test]
fn buffered_packets_come_after_their_length() {
    let mut stream: &[u8] = &[0, 5, 1, 2, 3, 0, 2, 0, 6, 9];
    assert_eq!(framed(&mut stream), Some(vec![1, 2, 3]));
    assert_eq!(framed(&mut stream), Some(vec![]));
    assert_eq!(framed(&mut stream), None, "cut off");
    let mut short: &[u8] = &[0, 1, 7];
    assert_eq!(framed(&mut short), None);
    let mut nothing: &[u8] = &[];
    assert_eq!(framed(&mut nothing), None);
}

/// A buffered packet is decoded in the format its SSRC names, whatever the
/// SETUP said; one whose SSRC names none is dropped.
#[test]
fn a_buffered_packet_is_decoded_in_the_format_its_ssrc_names() {
    let sound: Vec<f32> = (0..crate::rtp::FRAMES_PER_PACKET * 2)
        .map(|at| (at as f32 * 0.01).sin() / 2.0)
        .collect();
    let deep = Format::from_name("ALAC/48000/24/2").unwrap();
    let packet = |format: Format, ssrc: u32| {
        let first = crate::rtp::FIRST_BUFFERED | 5;
        let mut packet = crate::rtp::buffered_header(first, 352, ssrc).to_vec();
        packet.extend(format.encode(&sound));
        packet
    };
    for format in [Format::ALAC, deep] {
        let ssrc = format.buffered_ssrc().unwrap();
        let at = Instant::now();
        let (timestamp, opened) =
            open_buffered(&packet(format, ssrc), &Encryption::None, at).expect("decoded");
        assert_eq!(
            (opened.format, opened.seq, timestamp, opened.at),
            (format, 5, 352, at)
        );
        assert_eq!(format.decode(&format.encode(&sound)), Some(opened.samples));
    }
    let now = Instant::now();
    assert!(open_buffered(&packet(Format::ALAC, 7), &Encryption::None, now).is_none());
    let pcm_named_alac = packet(Format::PCM, Format::ALAC.buffered_ssrc().unwrap());
    assert!(open_buffered(&pcm_named_alac, &Encryption::None, now).is_none());
}

/// A packet that carries earlier frames is opened to its own and to them;
/// one that says that it carries more than it does, or whose headers don't
/// end, is dropped, as is one too short for its seal.
#[test]
fn a_packet_that_carries_earlier_frames_is_opened_to_each() {
    let frame = |level: f32| Format::PCM.encode(&[level; 4]);
    let [first, second, third] = [0.1, 0.2, 0.3].map(frame);
    let earlier = [(1_352, &second[..]), (1_000, &first[..])];
    let (clear, blocks) = crate::rtp::redundant(&third, 1_704, earlier, 1_000);
    let header = crate::rtp::redundant_header(false, 9, 1_704, 7);
    let key = [3; 32];
    let nonce = [5; 8];
    let sealed = [
        &header[..],
        &clear,
        &crypto::seal(&key, nonce, &header[4..12], &blocks),
        &nonce,
    ]
    .concat();
    let plain = [&header[..], &clear, &blocks].concat();
    let now = Instant::now();
    let opened = |packet: &[u8], encryption| open(packet, &encryption, Format::PCM, now);
    for (packet, encryption) in [
        (&plain, Encryption::None),
        (&sealed, Encryption::Sealed(key)),
    ] {
        let (timestamp, packet) = opened(packet, encryption).expect("opened");
        assert_eq!((packet.seq, timestamp), (9, 1_704));
        assert_eq!(packet.frame, third);
        assert_eq!(Some(packet.samples), Format::PCM.decode(&third));
        assert_eq!(
            packet.earlier,
            [(1_352, second.clone()), (1_000, first.clone())]
        );
    }
    let blocks_from = header.len() + clear.len();
    // Cut off in the header, the headers after it, or the earlier frames.
    for length in 0..blocks_from + first.len() + second.len() {
        assert!(
            opened(&plain[..length], Encryption::None).is_none(),
            "{length}"
        );
    }
    for length in 0..sealed.len() {
        let packet = &sealed[..length];
        assert!(
            opened(packet, Encryption::Sealed(key)).is_none(),
            "{length}"
        );
    }
}
