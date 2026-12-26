use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Instant;

use super::*;
use crate::fake::{FakeReceiver, Kind};

#[test]
fn a_sender_made_afresh_has_an_id_of_its_own_like_a_mac_address() {
    let (one, other) = (Sender::new("One"), Sender::default());
    assert_ne!(one.id, other.id);
    for id in [one.id, other.id] {
        let bytes: Vec<u8> = id
            .split(':')
            .map(|byte| {
                assert_eq!(byte.len(), 2, "{id}");
                assert_eq!(byte, byte.to_uppercase(), "{id}");
                u8::from_str_radix(byte, 16).unwrap()
            })
            .collect();
        assert_eq!(bytes.len(), 6, "{id}");
        assert_eq!(bytes[0] & 0x03, 0x02, "made up, for one device: {id}");
    }
    assert_eq!(other.name, "AirPlay");
}

/// The receiver going is told once, though the keepalive and the event
/// connection may both find it, and nothing after.
#[test]
fn the_receiver_going_is_told_once() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let clock = Clock::stepped(Instant::now());
    let (control, mut told) = Control::connect(&fake.device(), None, clock).unwrap();
    assert!(!control.gone());
    control.lost();
    control.lost();
    assert!(control.gone());
    assert_eq!(told.try_recv(), Ok(Event::Gone));
    assert!(told.try_recv().is_err(), "once, and they end");
}

/// A session with the fake speaker, set up, going by `clock`: its
/// keepalive waits for feedback's time on it.
fn set_up(fake: &FakeReceiver, clock: &Clock) -> Control {
    let (mut control, _events) = Control::connect(&fake.device(), None, clock.clone()).unwrap();
    control.setup(&Sender::new("Plays test")).unwrap();
    control
}

fn feedback(fake: &FakeReceiver) -> usize {
    fake.state().requests("POST", "/feedback").len()
}

/// Feedback goes every two seconds of the session's clock, and none
/// before. Waiting for the next, the keepalive ends at once as the
/// session stops, sending none.
#[test]
fn feedback_goes_every_two_seconds_and_none_before() {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start(Kind::Speaker);
    let control = set_up(&fake, &clock);
    for sent in 1..=3 {
        // The keepalive waits for its time.
        clock.until_waiting(1);
        clock.step(FEEDBACK - Duration::from_nanos(1));
        assert_eq!(feedback(&fake), sent - 1, "none before its time");
        clock.step(Duration::from_nanos(1));
        assert!(fake.wait_for(|state| state.requests("POST", "/feedback").len() == sent));
    }
    clock.until_waiting(1);
    control.stop();
    assert_eq!(clock.waiting(), 0);
    assert_eq!(feedback(&fake), 3, "none as it stopped");
}

/// The first feedback is due two seconds from setup, however late the
/// keepalive's thread first runs: the clock stepped there at once, before
/// the thread may have read it, has it sent.
#[test]
fn the_first_feedback_is_due_from_setup_however_late_its_thread_runs() {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start(Kind::Speaker);
    let control = set_up(&fake, &clock);
    clock.step(FEEDBACK);
    assert!(fake.wait_for(|state| state.requests("POST", "/feedback").len() == 1));
    clock.until_waiting(1);
    control.stop();
    assert_eq!(feedback(&fake), 1);
}

/// A response to a command, numbered `id`, as the receiver says it.
fn response(id: u64) -> Dictionary {
    let mut response = Dictionary::new();
    response.insert("kind".into(), "response".into());
    response.insert("messageID".into(), Value::Integer(id.into()));
    response
}

/// The answer `control` has to the command that asked with `id`, asked on
/// a thread of its own, and `control` back once it has it.
fn asking(control: Control, id: u64) -> std::thread::JoinHandle<(Result<Dictionary>, Control)> {
    std::thread::spawn(move || (control.answer(id), control))
}

/// What waits for the answer to the command that asked gets it as it
/// comes, with no time gone: answers to others before it are let go of.
#[test]
fn an_answer_is_waited_for_till_it_comes() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let fake = FakeReceiver::start(Kind::Speaker);
    let asking = asking(set_up(&fake, &clock), 7);
    // The keepalive, and what asks.
    clock.until_waiting(2);
    fake.say(response(5));
    fake.say(response(7));
    let (answered, control) = asking.join().unwrap();
    assert_eq!(unsigned(answered.unwrap().get("messageID")), Some(7));
    assert_eq!(clock.now(), start, "never stepped");
    assert_eq!(control.forget_answers(), 0, "the one before it let go of");
    control.stop();
}

/// An answer that never comes is given up on once its time is up on the
/// session's clock, and not before.
#[test]
fn an_answer_that_never_comes_is_given_up_on_in_time() {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start(Kind::Speaker);
    let asking = asking(set_up(&fake, &clock), 1);
    clock.until_waiting(2);
    clock.step(REPLY_TIMEOUT - Duration::from_nanos(1));
    // The keepalive, its feedback due on the way, sends it and waits for
    // the next.
    assert!(fake.wait_for(|state| state.requests("POST", "/feedback").len() == 1));
    clock.until_waiting(2);
    assert!(!asking.is_finished(), "short of its time, it waits on");
    clock.step(Duration::from_nanos(1));
    let (given_up, control) = asking.join().unwrap();
    assert!(
        matches!(&given_up, Err(Error::Protocol(why)) if why.contains("no answer")),
        "{given_up:?}"
    );
    control.stop();
}

/// The event connection closing while an answer's waited for says so at
/// once, however much of its time is left.
#[test]
fn the_event_connection_closing_ends_the_wait_for_an_answer_at_once() {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start(Kind::Speaker);
    let asking = asking(set_up(&fake, &clock), 1);
    clock.until_waiting(2);
    fake.end_session();
    let (ended, control) = asking.join().unwrap();
    assert!(
        matches!(&ended, Err(Error::Protocol(why)) if why.contains("no event connection")),
        "{ended:?}"
    );
    assert!(control.gone());
    control.stop();
}

/// An AirPlay 1 TV open to everyone, as an Apple TV 3, gives an event
/// connection without pairing: it's plain, as the control connection is,
/// and what it says and answers on it is heard.
#[test]
fn an_airplay_1_tv_open_to_everyone_talks_back_plainly() {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start(Kind::OldTv);
    let control = set_up(&fake, &clock);
    assert!(control.secret.is_none(), "not paired");
    assert!(control.hears());
    // What it said first is answered.
    assert!(fake.wait_for(|state| state.event_reply == Some(200)));
    let asking = asking(control, 3);
    clock.until_waiting(2);
    fake.say(response(3));
    let (answered, control) = asking.join().unwrap();
    assert_eq!(unsigned(answered.unwrap().get("messageID")), Some(3));
    control.stop();
}

/// The AirPlay 1 TV closing its plain event connection ends the session.
#[test]
fn an_airplay_1_tv_closing_its_event_connection_ends_the_session() {
    let fake = FakeReceiver::start(Kind::OldTv);
    let clock = Clock::stepped(Instant::now());
    let (mut control, mut events) = Control::connect(&fake.device(), None, clock).unwrap();
    control.setup(&Sender::new("Plays test")).unwrap();
    assert!(fake.wait_for(|state| state.event_reply.is_some()));
    fake.end_session();
    assert_eq!(network::events::wait(&mut events), Some(Event::Gone));
    assert!(control.gone());
    control.stop();
}

/// A MediaRemote command, `code`, as a receiver asks for it on the event
/// connection, `with_params` or with none.
fn media_remote(code: &str, with_params: bool) -> Dictionary {
    let mut command = Dictionary::new();
    command.insert("type".into(), "sendMediaRemoteCommand".into());
    command.insert("value".into(), code.into());
    if with_params {
        let mut params = Dictionary::new();
        params.insert("kMRMediaRemoteOptionSenderID".into(), "Home".into());
        command.insert("params".into(), Value::Dictionary(params));
    }
    command
}

/// What the receiver asks for on the event connection, as MediaRemote
/// does, is told as the session's events, in turn, and so is the volume it
/// was set to; what it asks for that isn't taken, as to shuffle, isn't.
#[test]
fn what_a_receiver_asks_for_is_told_as_the_sessions_events() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let clock = Clock::stepped(Instant::now());
    let (mut control, mut events) = Control::connect(&fake.device(), None, clock).unwrap();
    control.setup(&Sender::new("Plays test")).unwrap();
    fake.say(media_remote("nitm", true));
    fake.say(media_remote("shtg", true));
    let mut turned_down = media_remote("dvlc", true);
    turned_down.insert("volume".into(), Value::Real(0.25));
    fake.say(turned_down);
    fake.say(media_remote("paus", true));
    for told in [
        Event::Command(Command::Next),
        Event::Volume(0.25),
        Event::Command(Command::Pause),
    ] {
        assert_eq!(network::events::wait(&mut events), Some(told));
    }
    control.stop();
}

/// A pause with no `params` soon after the event connection is made is the
/// receiver's own, as an Apple TV pauses as its TV turns on, and isn't
/// told; one later is.
#[test]
fn a_pause_the_receiver_makes_as_it_wakes_is_let_be() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let clock = Clock::stepped(Instant::now());
    let (mut control, mut events) = Control::connect(&fake.device(), None, clock.clone()).unwrap();
    control.setup(&Sender::new("Plays test")).unwrap();
    fake.say(media_remote("paus", false));
    fake.say(media_remote("play", false));
    assert_eq!(
        network::events::wait(&mut events),
        Some(Event::Command(Command::Play))
    );
    clock.step(WAKING);
    fake.say(media_remote("paus", false));
    assert_eq!(
        network::events::wait(&mut events),
        Some(Event::Command(Command::Pause))
    );
    control.stop();
}

const RECEIVER: [u8; 4] = [192, 168, 1, 20];

/// The receiver's clock request is answered with the time it was sent,
/// another's is not, nor what's no clock request.
#[test]
fn the_clock_answers_the_receivers_requests_alone() {
    let request = rtp::receiver::timing_request(1, 111);
    let from_receiver = (RECEIVER, 7011).into();
    let answer = timing_answer(RECEIVER.into(), from_receiver, &request, 42).unwrap();
    assert_eq!(answer[8..16], 111u64.to_be_bytes());
    assert_eq!(answer[16..24], 42u64.to_be_bytes());
    let stranger = "192.168.1.99:7011".parse().unwrap();
    assert_eq!(timing_answer(RECEIVER.into(), stranger, &request, 42), None);
    assert_eq!(
        timing_answer(RECEIVER.into(), from_receiver, b"nonsense", 42),
        None
    );
}

/// The timing socket answers the receiver, and a request from another
/// address before the receiver's gets no answer. The two come from the
/// loopback's two addresses, to a socket that takes both.
#[test]
fn the_timing_socket_answers_the_receiver_alone() {
    let Ok(receiver) = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)) else {
        eprintln!("skipped: no IPv6 loopback");
        return;
    };
    let timing = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).unwrap();
    let port = timing.local_addr().unwrap().port();
    let stranger = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let stop = Arc::new(Stop::default());
    let answering = thread::spawn(answer_timing(
        timing,
        Ipv6Addr::LOCALHOST.into(),
        Arc::clone(&stop),
    ));

    let to_stranger = (Ipv4Addr::LOCALHOST, port);
    stranger
        .send_to(&rtp::receiver::timing_request(1, 111), to_stranger)
        .unwrap();
    let to_receiver = (Ipv6Addr::LOCALHOST, port);
    receiver
        .send_to(&rtp::receiver::timing_request(1, 222), to_receiver)
        .unwrap();
    let mut answer = [0; 64];
    let n = receiver.recv(&mut answer).unwrap();
    assert_eq!(n, 32);
    assert_eq!(answer[8..16], 222u64.to_be_bytes());
    // The stranger's came first, so an answer to it would be there by now.
    stranger.set_nonblocking(true).unwrap();
    let unanswered = stranger.recv(&mut answer).map_err(|error| error.kind());
    assert_eq!(unanswered, Err(std::io::ErrorKind::WouldBlock));

    stop.stop();
    answering.join().unwrap();
}
