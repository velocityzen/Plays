use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;
use crate::audio::frames;
use crate::message::Reader;
use crate::rtp::{CHANNELS, FRAMES_PER_PACKET};
use crate::{AudioStream, Event, Sender};

/// Ask for `GET /info` on a connection of its own, as one that isn't
/// paired may.
fn ask_info(fake: &FakeReceiver) -> TcpStream {
    let mut stream = TcpStream::connect(fake.address).unwrap();
    stream
        .write_all(b"GET /info HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    stream
}

/// A wait for its state is woken as another thread changes it.
#[test]
fn a_wait_for_its_state_is_woken_as_it_changes() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let (go, going) = mpsc::channel();
    let changing = &fake;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            going.recv().unwrap();
            changing.state().pin_shown = true;
        });
        go.send(()).unwrap();
        assert!(fake.wait_for(|state| state.pin_shown));
    });
}

/// An answer held is sent once it's let go of.
#[test]
fn an_answer_held_comes_once_let_go_of() {
    let fake = FakeReceiver::start(Kind::Speaker);
    fake.state().held = Some("/info");
    let mut stream = ask_info(&fake);
    fake.wait_for(|state| !state.requests("GET", "/info").is_empty());
    fake.state().held = None;
    let answer = Reader::default().read(&mut stream).unwrap().unwrap();
    assert_eq!(answer.status(), 404);
}

/// An answer cut short comes without its last byte; with the cut let go
/// of, the next comes whole.
#[test]
fn an_answer_cut_short_comes_without_its_last_byte() {
    let fake = FakeReceiver::start(Kind::Speaker);
    fake.state().cut = Some("/info");
    let mut stream = ask_info(&fake);
    let whole = b"HTTP/1.1 404 Refused\r\nContent-Length: 0\r\n\r\n";
    let mut came = vec![0; whole.len() - 1];
    stream.read_exact(&mut came).unwrap();
    assert_eq!(came, whole[..whole.len() - 1]);
    fake.state().cut = None;
    stream
        .write_all(b"GET /info HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    let mut came = vec![0; whole.len()];
    stream.read_exact(&mut came).unwrap();
    assert_eq!(came, whole, "the next, whole, and nothing before it");
}

/// Each packet comes with when it came on the fake's clock, not the
/// sender's.
#[test]
fn each_packet_comes_with_when_it_came_on_its_clock() {
    let start = Instant::now();
    let (heard, sent) = (Clock::stepped(start), Clock::stepped(start));
    let fake = FakeReceiver::start_with_clock(Kind::Speaker, heard.clone());
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &Sender::new("Plays test"),
        None,
        &|_| None,
        sent.clone(),
    )
    .unwrap();
    let packet = vec![0.0; FRAMES_PER_PACKET * CHANNELS];
    stream.write(&packet).unwrap();
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    let later = Duration::from_secs(5);
    heard.step(later);
    // Due, so it goes at once.
    sent.step(frames(FRAMES_PER_PACKET as u64, 44_100));
    stream.write(&packet).unwrap();
    assert!(fake.wait_for(|state| state.packets.len() == 2));
    let came: Vec<Instant> = fake
        .state()
        .packets
        .values()
        .map(|packet| packet.at)
        .collect();
    assert_eq!(came, [start, start + later]);
    stream.stop();
}

/// An answer held when it goes away isn't sent: the connection closes,
/// and what served it ends.
#[test]
fn an_answer_held_as_it_goes_away_isnt_sent() {
    let fake = FakeReceiver::start(Kind::Speaker);
    fake.state().held = Some("/info");
    let mut stream = ask_info(&fake);
    fake.wait_for(|state| !state.requests("GET", "/info").is_empty());
    fake.go_away();
    assert_eq!(stream.read(&mut [0; 64]).unwrap(), 0, "closed, unanswered");
    assert!(fake.wait_for(|state| state.closed == state.connections));
}

/// A session ended once the sender's on its event connection, before
/// that's taken, ends as it's taken: the sender hears it went.
#[test]
fn a_session_ended_before_its_event_connection_is_taken_ends_as_it_is() {
    let fake = FakeReceiver::start(Kind::Speaker);
    fake.state().events_held = true;
    let (stream, mut events) =
        AudioStream::connect(&fake.device(), None, &Sender::new("Plays test")).unwrap();
    fake.end_session();
    fake.state().events_held = false;
    assert_eq!(network::events::wait(&mut events), Some(Event::Gone));
    stream.stop();
}

/// A session set up after one ended keeps its event connection: it says
/// something on it, and the sender answers.
#[test]
fn a_session_set_up_after_one_ended_keeps_its_event_connection() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let sender = Sender::new("Plays test");
    // Ended before it said anything, so what's answered is the next's.
    fake.state().events_held = true;
    let (first, mut events) = AudioStream::connect(&fake.device(), None, &sender).unwrap();
    fake.end_session();
    fake.state().events_held = false;
    assert_eq!(network::events::wait(&mut events), Some(Event::Gone));
    first.stop();
    let (next, _events) = AudioStream::connect(&fake.device(), None, &sender).unwrap();
    assert!(fake.wait_for(|state| state.event_reply == Some(200)));
    next.stop();
}

/// What it's told of its peers is there as soon as it's seen to be told.
#[test]
fn the_peers_it_is_told_are_there_once_the_request_is() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let here = IpAddr::from(Ipv4Addr::LOCALHOST);
    let mut peers = Vec::new();
    Value::Array(vec![here.to_string().into(); 2])
        .to_writer_binary(&mut peers)
        .unwrap();
    let request = Received {
        method: "SETPEERS".into(),
        uri: "/peer-list-changed".into(),
        headers: Vec::new(),
        body: peers,
        sealed: true,
    };
    std::thread::scope(|scope| {
        scope.spawn(|| fake.fake.heard(Heard::Request(request)));
        let told = (fake.fake.state).wait_until(|state| !state.requests.is_empty());
        assert_eq!(told.peers, [here; 2]);
    });
}
