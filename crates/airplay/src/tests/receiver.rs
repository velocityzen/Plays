use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::Arc;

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

/// An owner that keeps what it hears, and plays nothing.
#[derive(Default)]
struct Kept(Watched<Vec<Heard>>);

impl Kept {
    /// Whether it heard what `wanted` is true of.
    fn heard(&self, wanted: impl Fn(&Heard) -> bool) -> bool {
        self.0.lock().iter().any(wanted)
    }

    /// Once it's heard what `wanted` is true of, however long that takes.
    fn waits_to_hear(&self, wanted: impl Fn(&Heard) -> bool) {
        drop(self.0.wait_until(|heard| heard.iter().any(&wanted)));
    }

    /// The PIN it was last asked to show.
    fn pin(&self) -> String {
        let heard = self.0.lock();
        let pin = heard.iter().rev().find_map(|heard| match heard {
            Heard::ShowPin(pin) => Some(pin.clone()),
            _ => None,
        });
        pin.expect("a PIN shown")
    }
}

impl Owner for Kept {
    fn heard(&self, heard: Heard) {
        self.0.lock().push(heard);
    }

    fn playback_info(&self) -> std::result::Result<Dictionary, u16> {
        Ok(Dictionary::new())
    }

    fn command(&self, _: Dictionary, told: Option<Told>) -> Option<Dictionary> {
        let asked = told == Some(Told::Asked);
        asked.then(|| queue_info(None, &Dictionary::new(), true, true))
    }
}

fn sender() -> Sender {
    Sender::new("Plays test")
}

fn start(kind: Kind, secret: &str) -> (Receiver, Arc<Kept>) {
    start_as(kind, secret, Identity::new())
}

fn start_as(kind: Kind, secret: &str, identity: Identity) -> (Receiver, Arc<Kept>) {
    start_at(Ipv4Addr::LOCALHOST.into(), kind, secret, identity)
}

fn start_at(
    address: IpAddr,
    kind: Kind,
    secret: &str,
    identity: Identity,
) -> (Receiver, Arc<Kept>) {
    let kept = Arc::new(Kept::default());
    let config = Config {
        kind,
        address,
        identity,
        secret: secret.into(),
        clock: Clock::system(),
    };
    let receiver = Receiver::start(config, Arc::clone(&kept) as Arc<dyn Owner>).unwrap();
    (receiver, kept)
}

/// The receiver as a browser finds it, from what it announces, a `model`
/// saying `features`, on this computer.
fn device(receiver: &Receiver, (model, features): (&str, &str)) -> Device {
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
fn pair(receiver: &Receiver, kept: &Kept) -> Credentials {
    let pairing = PinPairing::start(&device(receiver, TV)).unwrap();
    pairing.finish(&kept.pin()).unwrap()
}

/// Whether a session with `credentials` is let in.
fn verifies(receiver: &Receiver, credentials: &Credentials) -> crate::Result<()> {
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

/// Wait till as many of its threads as `count` wait on what comes.
fn wait_for_waiting(receiver: &Receiver, count: usize) {
    let shared = &receiver.shared;
    let mut waiting = lock(&shared.waiting);
    while waiting.len() != count {
        waiting = shared
            .waiting_changed
            .wait(waiting)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    let paired = receiver.paired();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].id, credentials.id());
    let told = Heard::Paired(paired[0].clone());
    assert!(kept.heard(|heard| format!("{heard:?}") == format!("{told:?}")));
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
    assert!(receiver.paired().is_empty());
    assert!(!kept.heard(|heard| matches!(heard, Heard::Paired(_))));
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
        paired: receiver.paired(),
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
    receiver.forget("not paired");
    assert_eq!(receiver.paired().len(), 2);

    receiver.forget(one.id());
    let paired = receiver.paired();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].id, other.id());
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
    assert!(receiver.paired().is_empty(), "nothing kept");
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
/// Stopped, it closes its connections and takes no more.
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
    assert!(receiver.has_clock());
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
    receiver.stop();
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
    kept.0
        .wait_until(|heard| heard.iter().any(|heard| matches!(heard, Heard::Closed)));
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
    assert_eq!(receiver.paired()[0].id, credentials.id());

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

/// Stopping wakes every thread of its waiting on what comes: for a
/// connection, or for sound; on one address, or on every one.
#[test]
fn stopping_wakes_every_thread_waiting_on_what_comes() {
    for address in [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED] {
        let (receiver, _kept) = start_at(address.into(), Kind::Speaker, "", Identity::new());
        let device = device(&receiver, SPEAKER);
        let (stream, _events) = AudioStream::connect(&device, None, &sender()).unwrap();
        // Its listener, and the sockets sound and control packets come to:
        // the event listener's done once the sender's on it.
        wait_for_waiting(&receiver, 3);
        receiver.stop();
        wait_for_waiting(&receiver, 0);
        stream.stop();
    }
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
    assert_eq!(kept.0.lock().iter().find_map(format), Some(Format::PCM));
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
    assert!(!receiver.shared.begin(1), "closed, it takes nothing over");

    // Its listener, and the second's sockets for sound and control packets.
    wait_for_waiting(&receiver, 3);
    send_sound(before, 1);
    send_sound(after, 2);
    kept.waits_to_hear(|heard| sound(heard).is_some());
    let seqs: Vec<_> = kept
        .0
        .lock()
        .iter()
        .filter_map(sound)
        .map(|packet| packet.seq)
        .collect();
    assert_eq!(seqs, [2]);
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
        let (mut second, mut second_events) = connect();
        assert!(first.pause().is_err(), "{kind:?}: closed");
        assert_eq!(
            wait_for(&mut first_events, |event| *event == Event::Gone),
            Some(Event::Gone),
            "{kind:?}"
        );
        drop(first);
        second.pause().unwrap();
        assert!(receiver.has_clock(), "{kind:?}: the second's");
        receiver.say(Dictionary::new());
        kept.waits_to_hear(|heard| matches!(heard, Heard::EventAnswer { first: false, .. }));
        let replaced = |heard: &&Heard| matches!(heard, Heard::Replaced);
        assert_eq!(kept.0.lock().iter().filter(replaced).count(), 1);
        // Told as the second set up, and nothing of the first's after.
        assert!(!kept.heard(|heard| matches!(heard, Heard::EventsClosed)));

        receiver.end_session();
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
    assert_eq!(kept.0.lock().iter().find_map(samples), Some(packet));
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
