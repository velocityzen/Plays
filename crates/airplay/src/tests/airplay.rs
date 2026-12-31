//! Sessions against the fake receiver: pairing, a TV playing a URL, and
//! sound to every kind of speaker. Sessions that wait for a time go by a
//! clock the test steps.

use std::time::{Duration, Instant};

use network::clock::Clock;
use network::events::wait;

use crate::audio::{frames, latency};
use crate::connection::REPLY_TIMEOUT;
use crate::fake::{self, FakeReceiver, Kind};
use crate::rtp::{CHANNELS, FRAMES_PER_PACKET};
use crate::session::FEEDBACK;
use crate::*;

const PIN: &str = "4719";

fn sender() -> Sender {
    Sender::new("Plays test")
}

/// Stereo samples, no two frames alike, each a 16-bit one, which every
/// format carries as it is.
fn sound(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let sample = ((i % 20_000) as f32 - 10_000.0) / 32_768.0;
            [sample, -sample]
        })
        .collect()
}

/// A clock the test steps, from now.
fn stepped() -> Clock {
    Clock::stepped(Instant::now())
}

/// Step `clock` on to `at`.
fn step_to(clock: &Clock, at: Instant) {
    clock.step(at.saturating_duration_since(clock.now()));
}

/// When the `packet`th packet of a stream that started at `start` is due.
fn due(start: Instant, packet: usize) -> Instant {
    start + frames((packet * FRAMES_PER_PACKET) as u64, 44_100)
}

/// Write `sound` to `stream`, which starts afresh, a packet at a time,
/// `clock` stepped first to when each is due: each goes at once.
fn write_due(stream: &mut AudioStream, clock: &Clock, sound: &[f32]) {
    let start = clock.now();
    let (rate, size) = (stream.format().rate(), stream.format().frames());
    for (packet, samples) in sound.chunks(size * CHANNELS).enumerate() {
        step_to(clock, start + frames((packet * size) as u64, rate));
        stream.write(samples).unwrap();
    }
}

fn pair(fake: &FakeReceiver) -> Credentials {
    let pairing = PinPairing::start(&fake.device()).unwrap();
    assert!(fake.state().pin_shown, "the TV shows its PIN");
    pairing.finish(PIN).unwrap()
}

#[test]
fn a_tv_pairs_once_with_its_pin_and_is_verified_after() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let device = fake.device();
    assert_eq!(device.pairing(), Pairing::Pin);
    assert!(matches!(
        VideoSession::connect(&device, None, &sender()),
        Err(Error::NeedsPin)
    ));

    let credentials = pair(&fake);
    assert_eq!(fake.paired(), [credentials.id()]);
    // What pairing leaves is kept as text, and does for every session.
    let kept = Credentials::from_text(&credentials.to_text()).unwrap();
    for _ in 0..2 {
        let (session, _events) = VideoSession::connect(&device, Some(&kept), &sender()).unwrap();
        session.stop();
    }
    assert_eq!(fake.paired().len(), 1);
    assert_eq!(fake.state().requests("POST", "/pair-verify").len(), 4);
}

#[test]
fn a_wrong_pin_says_so_and_pairs_nothing() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let pairing = PinPairing::start(&fake.device()).unwrap();
    let Err(Error::Pairing(message)) = pairing.finish("0000") else {
        panic!("a wrong PIN doesn't pair")
    };
    assert!(message.contains("PIN"), "{message}");
    assert!(fake.paired().is_empty());
}

#[test]
fn a_receiver_that_lets_only_some_senders_in_says_so() {
    let tv = FakeReceiver::start(Kind::Tv { pin: PIN });
    tv.state().refuse_pairing = true;
    assert!(matches!(
        PinPairing::start(&tv.device()),
        Err(Error::Refused)
    ));
    assert!(!tv.state().pin_shown);
    let speaker = FakeReceiver::start(Kind::Speaker);
    speaker.state().refuse_pairing = true;
    assert!(matches!(
        AudioStream::connect(&speaker.device(), None, &sender()),
        Err(Error::Refused)
    ));
    assert_eq!(
        Error::Refused.to_string(),
        "it doesn't let this computer play to it"
    );
}

#[test]
fn credentials_for_another_tv_dont_verify() {
    let one = FakeReceiver::start(Kind::Tv { pin: PIN });
    let other = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&one);
    assert!(matches!(
        VideoSession::connect(&other.device(), Some(&credentials), &sender()),
        Err(Error::Forgotten(_))
    ));
}

#[test]
fn a_tv_that_cant_play_the_url_says_why() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    session
        .play(
            "http://192.0.2.1:8080/stream/master.m3u8",
            0.0,
            Some(60.0),
            true,
        )
        .unwrap();
    // As it says why, once it couldn't.
    let mut error = plist::Dictionary::new();
    error.insert("domain".into(), "CoreMediaErrorDomain".into());
    error.insert("code".into(), plist::Value::Integer((-16847).into()));
    let mut playback = plist::Dictionary::new();
    playback.insert("error".into(), plist::Value::Dictionary(error));
    fake.state().playback = playback;
    let Err(Error::Unplayable(why)) = session.playback_info() else {
        panic!("it can't play it")
    };
    assert_eq!(why, "CoreMediaErrorDomain -16847");
    assert_eq!(
        Error::Unplayable(why).to_string(),
        "it can't play this: CoreMediaErrorDomain -16847"
    );
    // Or that it couldn't, alone.
    let mut playback = plist::Dictionary::new();
    playback.insert("error".into(), plist::Dictionary::new().into());
    fake.state().playback = playback;
    let Err(Error::Unplayable(why)) = session.playback_info() else {
        panic!("it can't play it")
    };
    assert_eq!(why, "an unknown error");
    session.stop();
}

/// The SETUPs it was sent: the session's, then the stream's.
fn setups(fake: &FakeReceiver) -> Vec<plist::Dictionary> {
    fake.state()
        .requests
        .iter()
        .filter(|request| request.method == "SETUP")
        .map(fake::Received::dictionary)
        .collect()
}

/// Commands go encrypted on the remote-control stream it was asked for,
/// naming the session and the stream.
fn commands_go_on_the_stream(fake: &FakeReceiver) {
    let setups = setups(fake);
    let stream = setups[1]["streams"].as_array().unwrap()[0]
        .as_dictionary()
        .unwrap()
        .clone();
    assert_eq!(stream["type"].as_unsigned_integer(), Some(130));
    assert_eq!(
        stream["clientTypeUUID"].as_string(),
        Some("A6B27562-B43A-4F2D-B75F-82391E250194")
    );
    let state = fake.state();
    let command = state.requests("POST", "/command")[0];
    assert!(command.sealed, "it's said encrypted");
    assert_eq!(command.header("X-Apple-StreamID"), Some("1"));
    assert_eq!(
        command.header("X-Apple-Session-ID"),
        setups[0]["sessionUUID"].as_string(),
        "the session's"
    );
}

#[test]
fn a_tv_plays_a_url_queued_and_is_driven_while_it_does() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    let url = "http://192.0.2.1:8080/stream/master.m3u8";
    session.play(url, 12.0, Some(60.0), true).unwrap();
    assert_eq!(
        session.playback_info().unwrap(),
        PlaybackInfo {
            state: PlaybackState::Playing,
            position: 12.0,
            duration: Some(60.0),
            loaded: None,
        }
    );
    session.pause().unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Paused
    );
    session.seek(30.5).unwrap();
    assert_eq!(session.playback_info().unwrap().position, 30.5);
    session.resume().unwrap();
    session.set_volume(0.8, false).unwrap();
    assert!(
        fake.wait_for(|state| state.event_reply == Some(200)),
        "it answers the TV"
    );
    let first = {
        let state = fake.state();
        assert_eq!(
            state.items,
            [fake::Item {
                url: url.into(),
                start: 12.0
            }]
        );
        assert_eq!(state.rates, [1.0, 0.0, 1.0]);
        assert_eq!(state.seeks, [30.5]);
        assert_eq!(state.volume_db, -6.0);
        assert!(
            state.requests("POST", "/play").is_empty(),
            "it'd play nothing"
        );
        assert!(
            state.commands.iter().any(|command| {
                command["type"].as_string() == Some("setProperty")
                    && command["property"].as_string() == Some("actionAtItemEnd")
                    && command["value"].as_signed_integer() == Some(1)
            }),
            "paused at the end, not gone"
        );
        let item = state.commands[0]["item"].as_dictionary().unwrap();
        item["uuid"].as_string().unwrap().to_owned()
    };
    commands_go_on_the_stream(&fake);

    // Given again, the one before goes, and it plays the new one.
    session.play(url, 5.0, Some(60.0), false).unwrap();
    assert_eq!(
        session.playback_info().unwrap(),
        PlaybackInfo {
            state: PlaybackState::Paused,
            position: 5.0,
            duration: Some(60.0),
            loaded: None,
        }
    );
    let removed: Vec<_> = fake
        .state()
        .commands
        .iter()
        .filter(|command| command["type"].as_string() == Some("removePlayQueueItem"))
        .map(|command| command["item"].as_dictionary().unwrap()["uuid"].clone())
        .collect();
    assert_eq!(removed, [plist::Value::String(first)]);
    session.seek(6.0).unwrap();
    assert_eq!(
        session.playback_info().unwrap().position,
        6.0,
        "the new one"
    );

    // Played to the end, it stops.
    fake.state()
        .playback
        .insert("playbackState".into(), "stopped".into());
    assert_eq!(session.playback_info().unwrap().state, PlaybackState::Ended);
    session.stop();
    let state = fake.state();
    assert_eq!(state.requests("POST", "/stop").len(), 1);
    assert!(
        state
            .requests
            .iter()
            .any(|request| request.method == "TEARDOWN")
    );
}

/// tvOS holds an item set still before it's ready as loading, ready and
/// still, till it's set still again: set still again once it's ready, it
/// says it's paused, and is set nothing more.
#[test]
fn a_tv_given_a_url_paused_before_its_ready_is_paused_again_once_it_is() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    fake.state().ready_after = 2;
    let url = "http://192.0.2.1:8080/stream/master.m3u8";
    session.play(url, 12.0, Some(60.0), false).unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Loading,
        "not ready yet"
    );
    assert_eq!(fake.state().rates, [0.0]);
    // Ready, it says it's loading, and it's set still again.
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Loading
    );
    assert_eq!(fake.state().rates, [0.0, 0.0]);
    for _ in 0..3 {
        assert_eq!(
            session.playback_info().unwrap(),
            PlaybackInfo {
                state: PlaybackState::Paused,
                position: 12.0,
                duration: Some(60.0),
                loaded: None,
            }
        );
    }
    assert_eq!(fake.state().rates, [0.0, 0.0], "once");
    session.resume().unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    session.stop();
}

/// Given a URL to play, or one that never comes, it's set going once:
/// nothing is set again.
#[test]
fn a_tv_given_a_url_playing_or_one_never_ready_is_set_once() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    fake.state().ready_after = 2;
    let url = "http://192.0.2.1:8080/stream/master.m3u8";
    session.play(url, 12.0, Some(60.0), true).unwrap();
    let states: Vec<_> = (0..3)
        .map(|_| session.playback_info().unwrap().state)
        .collect();
    assert_eq!(
        states,
        [
            PlaybackState::Loading,
            PlaybackState::Playing,
            PlaybackState::Playing
        ]
    );
    assert_eq!(fake.state().rates, [1.0]);

    fake.state().never_ready = true;
    session.play(url, 5.0, Some(60.0), false).unwrap();
    for _ in 0..4 {
        assert_eq!(
            session.playback_info().unwrap().state,
            PlaybackState::Loading
        );
    }
    assert_eq!(fake.state().rates, [1.0, 0.0]);
    session.stop();
}

/// What it says to a command given up on isn't taken for the answer to the
/// next.
#[test]
fn an_answer_to_another_command_isnt_taken_for_this_ones() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    session
        .play(
            "http://192.0.2.1:8080/stream/master.m3u8",
            0.0,
            Some(60.0),
            true,
        )
        .unwrap();
    let mut info = plist::Dictionary::new();
    info.insert("playbackState".into(), "stopped".into());
    let mut late = plist::Dictionary::new();
    late.insert("kind".into(), "response".into());
    late.insert("messageID".into(), plist::Value::Integer(99.into()));
    late.insert("info".into(), plist::Value::Dictionary(info));
    fake.say(late);
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    session.stop();
}

/// Answers nobody asked for, however many it sends, are kept a few at
/// most, and none stands in the way of the answer to what's asked next.
#[test]
fn answers_nobody_asked_for_are_kept_a_few_at_most() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let unasked = |count| {
        let said = fake.state().said;
        for _ in 0..count {
            let mut late = plist::Dictionary::new();
            late.insert("kind".into(), "response".into());
            late.insert("messageID".into(), plist::Value::Integer(99.into()));
            fake.say(late);
        }
        assert!(fake.wait_for(|state| state.said == said + count));
    };
    let (mut control, _events) =
        crate::session::Control::connect(&fake.device(), Some(&credentials), Clock::system())
            .unwrap();
    control.setup(&sender()).unwrap();
    unasked(50);
    assert_eq!(control.forget_answers(), 4);
    control.stop();

    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    session
        .play(
            "http://192.0.2.1:8080/stream/master.m3u8",
            0.0,
            Some(60.0),
            true,
        )
        .unwrap();
    unasked(50);
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    session.stop();
}

#[test]
fn a_tv_without_the_queue_is_told_with_play_and_driven_while_it_plays() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    fake.state().no_queue = true;
    let credentials = pair(&fake);
    let sender = sender();
    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender).unwrap();
    let url = "http://192.0.2.1:8080/stream/master.m3u8";
    session.play(url, 12.0, Some(60.0), true).unwrap();
    assert_eq!(
        session.playback_info().unwrap(),
        PlaybackInfo {
            state: PlaybackState::Playing,
            position: 12.0,
            duration: Some(60.0),
            loaded: None,
        }
    );
    session.pause().unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Paused
    );
    session.seek(30.5).unwrap();
    assert_eq!(session.playback_info().unwrap().position, 30.5);
    session.resume().unwrap();
    {
        let state = fake.state();
        assert!(state.commands.is_empty());
        let play = state.requests("POST", "/play")[0];
        assert!(play.sealed, "it's said encrypted");
        let body = play.dictionary();
        assert_eq!(body["Content-Location"].as_string(), Some(url));
        assert_eq!(body["Start-Position-Seconds"].as_real(), Some(12.0));
        assert_eq!(
            body["SenderMACAddress"].as_string(),
            Some(sender.id.as_str())
        );
        assert!(play.header("X-Apple-Session-ID").is_some());
        assert_eq!(
            state
                .requests("POST", "/rate")
                .iter()
                .map(|rate| rate.query("value"))
                .collect::<Vec<_>>(),
            [Some(1.0), Some(0.0), Some(1.0)]
        );
        assert_eq!(
            state.requests("POST", "/scrub")[0].query("position"),
            Some(30.5)
        );
    }

    // The TV saying nothing once it played is the end.
    fake.state().playback.clear();
    assert_eq!(session.playback_info().unwrap().state, PlaybackState::Ended);
    session.stop();
    let state = fake.state();
    assert_eq!(state.requests("POST", "/stop").len(), 1);
    assert!(
        state
            .requests
            .iter()
            .any(|request| request.method == "TEARDOWN")
    );
}

/// A TV whose SETUP gives no event connection, where answers to what's
/// asked on the stream would come, is told with `/play`, and nothing
/// waits for an answer.
#[test]
fn a_tv_without_an_event_connection_is_told_with_play() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    fake.state().no_events = true;
    let credentials = pair(&fake);
    let (mut control, _events) =
        crate::session::Control::connect(&fake.device(), Some(&credentials), Clock::system())
            .unwrap();
    control.setup(&sender()).unwrap();
    assert!(!control.hears());
    // Told there's nothing to answer, not left to wait one out.
    assert!(matches!(
        control.answer(1),
        Err(Error::Protocol(why)) if why.contains("no event connection")
    ));
    control.stop();

    let (mut session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
    session
        .play(
            "http://192.0.2.1:8080/stream/master.m3u8",
            0.0,
            Some(60.0),
            true,
        )
        .unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    {
        // Asked with a request, answered, not a command awaiting one.
        let state = fake.state();
        assert!(state.commands.is_empty());
        assert_eq!(state.requests("POST", "/play").len(), 1);
        assert_eq!(state.requests("GET", "/playback-info").len(), 1);
    }
    session.stop();
}

/// A TV says how far it loaded, told what to play by the queue or with
/// `/play`, and says nothing of it for what it's given next.
#[test]
fn a_tv_says_how_far_it_loaded_however_its_told_what_to_play() {
    for no_queue in [false, true] {
        let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
        fake.state().no_queue = no_queue;
        let credentials = pair(&fake);
        let (mut session, _events) =
            VideoSession::connect(&fake.device(), Some(&credentials), &sender()).unwrap();
        let url = "http://192.0.2.1:8080/stream/master.m3u8";
        session.play(url, 12.0, Some(60.0), true).unwrap();
        fake.state().loads(&[(6.0, 18.5)]);
        let info = session.playback_info().unwrap();
        assert_eq!(info.loaded, Some(24.5), "told with /play: {no_queue}");
        session.seek(30.0).unwrap();
        let info = session.playback_info().unwrap();
        assert_eq!(info.loaded, None, "not there yet");

        session.play(url, 12.0, Some(60.0), true).unwrap();
        assert_eq!(session.playback_info().unwrap().loaded, None);
        session.stop();
    }
}

/// An AirPlay 1 TV open to everyone, as an Apple TV 3, takes AirPlay 2's
/// session unpaired, with an event connection all the same, and no
/// remote-control stream: it's told with `/play`, plain, and plays.
#[test]
fn an_airplay_1_tv_open_to_everyone_plays_a_url_unpaired() {
    let fake = FakeReceiver::start(Kind::OldTv);
    let device = fake.device();
    assert_eq!(device.pairing(), Pairing::None);
    assert!(device.shows_video() && !device.airplay2());
    let (mut session, _events) = VideoSession::connect(&device, None, &sender()).unwrap();
    let url = "http://192.0.2.1:8080/stream/master.m3u8";
    session.play(url, 12.0, Some(60.0), true).unwrap();
    // It says its buffer is empty, as it plays on.
    assert_eq!(
        session.playback_info().unwrap(),
        PlaybackInfo {
            state: PlaybackState::Playing,
            position: 12.0,
            duration: Some(60.0),
            loaded: None,
        }
    );
    session.pause().unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Paused
    );
    session.resume().unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    // Answered on the event connection.
    assert!(fake.wait_for(|state| state.event_reply == Some(200)));
    {
        let state = fake.state();
        assert!(
            state
                .requests
                .iter()
                .all(|request| !request.path().starts_with("/pair-")),
            "nothing paired"
        );
        assert!(state.commands.is_empty());
        let play = state.requests("POST", "/play")[0];
        assert!(!play.sealed, "it's said plain");
        assert_eq!(play.dictionary()["Content-Location"].as_string(), Some(url));
        assert_eq!(state.items.len(), 1);
    }
    let setups = setups(&fake);
    assert_eq!(setups.len(), 2, "the session's, then the stream asked for");
    session.stop();
    let state = fake.state();
    assert_eq!(state.requests("POST", "/stop").len(), 1);
    assert!(
        state
            .requests
            .iter()
            .any(|request| request.method == "TEARDOWN")
    );
}

/// An AirPlay 1 TV, as an Apple TV 3, starts where it's told by the share
/// of the length it's told too, and not by the seconds a later one goes
/// by; with no length, as a live stream has, it starts at the start.
#[test]
fn an_airplay_1_tv_starts_where_it_is_told_as_a_share_of_the_length() {
    let fake = FakeReceiver::start(Kind::OldTv);
    fake.state().duration = 1404.0;
    let (mut session, _events) = VideoSession::connect(&fake.device(), None, &sender()).unwrap();
    let url = "http://192.0.2.1:8080/stream/master.m3u8";
    let started = |session: &mut VideoSession| session.playback_info().unwrap().position;

    session.play(url, 300.0, Some(1404.0), true).unwrap();
    assert!((started(&mut session) - 300.0).abs() < 1e-9);
    let play = fake.state().requests("POST", "/play")[0].dictionary();
    assert_eq!(play["Start-Position-Seconds"].as_real(), Some(300.0));
    assert_eq!(play["Start-Position"].as_real(), Some(300.0 / 1404.0));

    // Past the end, at the end.
    session.play(url, 2000.0, Some(1404.0), true).unwrap();
    assert_eq!(started(&mut session), 1404.0);

    session.play(url, 300.0, None, true).unwrap();
    assert_eq!(started(&mut session), 0.0, "nothing to go by");
    let play = fake.state().requests("POST", "/play")[2].dictionary();
    assert!(play.get("Start-Position").is_none());
    session.stop();
}

/// An AirPlay 1 TV that ends the session ends it here too, as an AirPlay 2
/// one does.
#[test]
fn an_airplay_1_tv_ending_the_session_is_stopped_without_asking_it() {
    let fake = FakeReceiver::start(Kind::OldTv);
    let (session, mut events) =
        VideoSession::connect_with_clock(&fake.device(), None, &sender(), stepped()).unwrap();
    assert!(fake.wait_for(|state| state.event_reply.is_some()));
    fake.end_session();
    assert_eq!(wait(&mut events), Some(Event::Gone));
    session.stop();
    let state = fake.state();
    assert!(state.requests("POST", "/stop").is_empty());
}

/// An AirPlay 1 TV set to ask for the code it shows is paired with that
/// code, and given it again, by HTTP Digest, on each connection: once,
/// which lets the connection in.
#[test]
fn a_tv_asking_for_its_code_is_paired_with_it_and_given_it_on_each_connection() {
    let fake = FakeReceiver::start(Kind::CodeTv { code: "6268" });
    let device = fake.device();
    assert_eq!(device.pairing(), Pairing::Pin);
    assert!(matches!(
        VideoSession::connect(&device, None, &sender()),
        Err(Error::NeedsPin)
    ));
    let pairing = PinPairing::start(&device).unwrap();
    assert!(fake.state().pin_shown);
    let credentials = pairing.finish("6268").unwrap();
    assert_eq!(credentials.code(), Some("6268"));

    for _ in 0..2 {
        let (mut session, _events) =
            VideoSession::connect(&device, Some(&credentials), &sender()).unwrap();
        session
            .play(
                "http://192.0.2.1:8080/stream/master.m3u8",
                0.0,
                Some(60.0),
                true,
            )
            .unwrap();
        assert_eq!(
            session.playback_info().unwrap().state,
            PlaybackState::Playing
        );
        session.stop();
    }
    let state = fake.state();
    let given: Vec<_> = state
        .requests
        .iter()
        .filter(|request| request.header("Authorization").is_some())
        .collect();
    assert_eq!(given.len(), 2, "once on each connection");
    for request in given {
        assert_eq!(request.method, "SETUP");
        assert!(request.sealed, "on the paired connection, encrypted");
    }
}

/// A TV that shows another code since needs its PIN again: pairing anew
/// with the code it shows now lets it play.
#[test]
fn a_tv_that_shows_another_code_needs_its_pin_again() {
    let fake = FakeReceiver::start(Kind::CodeTv { code: "6268" });
    let device = fake.device();
    let credentials = PinPairing::start(&device)
        .and_then(|pairing| pairing.finish("6268"))
        .unwrap();
    fake.show_code("8259");
    assert!(matches!(
        VideoSession::connect(&device, Some(&credentials), &sender()),
        Err(Error::NeedsPin)
    ));
    let setups = fake
        .state()
        .requests
        .iter()
        .filter(|request| request.method == "SETUP")
        .count();
    assert_eq!(
        setups, 2,
        "asked, then given the old code, which it refused"
    );

    let credentials = PinPairing::start(&device)
        .and_then(|pairing| pairing.finish("8259"))
        .unwrap();
    let (session, _events) = VideoSession::connect(&device, Some(&credentials), &sender()).unwrap();
    session.stop();
}

/// Credentials without the code, as read back from where they're kept,
/// pair-verify, but the TV asking for its code needs its PIN again.
#[test]
fn a_tv_asking_for_a_code_not_known_needs_its_pin() {
    let fake = FakeReceiver::start(Kind::CodeTv { code: "6268" });
    let device = fake.device();
    let credentials = PinPairing::start(&device)
        .and_then(|pairing| pairing.finish("6268"))
        .unwrap();
    let kept = Credentials::from_text(&credentials.to_text()).unwrap();
    assert!(matches!(
        VideoSession::connect(&device, Some(&kept), &sender()),
        Err(Error::NeedsPin)
    ));
    let state = fake.state();
    assert_eq!(state.requests("POST", "/pair-verify").len(), 2);
    assert!(
        state
            .requests
            .iter()
            .all(|request| request.header("Authorization").is_none()),
        "nothing to give"
    );
}

/// A TV with a password is never paired with: it's given its password, by
/// HTTP Digest, once on each connection, and once when it's checked.
#[test]
fn a_tv_with_a_password_is_given_it_on_each_connection() {
    let fake = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let device = fake.device();
    assert_eq!(device.pairing(), Pairing::Password);
    assert!(matches!(
        VideoSession::connect(&device, None, &sender()),
        Err(Error::NeedsPassword)
    ));
    assert!(fake.state().requests.is_empty(), "asked nothing first");

    let credentials = PasswordPairing::start(&device)
        .and_then(|pairing| pairing.finish("aaa"))
        .unwrap();
    assert!(credentials.is_password());
    let kept = Credentials::from_text(&credentials.to_text()).unwrap();
    for _ in 0..2 {
        let (mut session, _events) =
            VideoSession::connect(&device, Some(&kept), &sender()).unwrap();
        session
            .play(
                "http://192.0.2.1:8080/stream/master.m3u8",
                0.0,
                Some(60.0),
                true,
            )
            .unwrap();
        assert_eq!(
            session.playback_info().unwrap().state,
            PlaybackState::Playing
        );
        session.stop();
    }
    let state = fake.state();
    let given: Vec<_> = state
        .requests
        .iter()
        .filter(|request| request.header("Authorization").is_some())
        .map(|request| request.method.as_str())
        .collect();
    assert_eq!(given, ["GET", "SETUP", "SETUP"]);
    assert!(state.requests.iter().all(|request| !request.sealed));
    assert!(
        state
            .requests
            .iter()
            .all(|request| !request.path().starts_with("/pair-")),
        "never paired with"
    );
}

/// A wrong password isn't taken, and a TV whose password is changed since
/// asks for it again.
#[test]
fn a_tv_refusing_a_password_asks_for_it_again() {
    let fake = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let device = fake.device();
    let wrong = PasswordPairing::start(&device).and_then(|pairing| pairing.finish("aab"));
    assert!(
        matches!(&wrong, Err(Error::Pairing(why)) if why == "the password is wrong"),
        "{wrong:?}"
    );
    let credentials = PasswordPairing::start(&device)
        .and_then(|pairing| pairing.finish("aaa"))
        .unwrap();
    fake.change_password("bbb");
    assert!(matches!(
        VideoSession::connect(&device, Some(&credentials), &sender()),
        Err(Error::NeedsPassword)
    ));
}

/// An AirPlay 2 TV with a password takes it as the PIN of transient
/// pairing, never 3939: when it's checked, and on each connection, which
/// is encrypted after, and plays. It's never asked for by HTTP Digest,
/// and nothing is kept paired.
#[test]
fn an_airplay_2_tv_with_a_password_pairs_with_it_on_each_connection() {
    let fake = FakeReceiver::start(Kind::LockedTv { password: "aaa" });
    let device = fake.device();
    assert!(device.airplay2());
    assert_eq!(device.pairing(), Pairing::Password);
    assert!(matches!(
        VideoSession::connect(&device, None, &sender()),
        Err(Error::NeedsPassword)
    ));
    assert!(fake.state().requests.is_empty(), "asked nothing first");

    let credentials = PasswordPairing::start(&device)
        .and_then(|pairing| pairing.finish("aaa"))
        .unwrap();
    assert!(credentials.is_password());
    let kept = Credentials::from_text(&credentials.to_text()).unwrap();
    let (mut session, _events) = VideoSession::connect(&device, Some(&kept), &sender()).unwrap();
    session
        .play(
            "http://192.0.2.1:8080/stream/master.m3u8",
            0.0,
            Some(60.0),
            true,
        )
        .unwrap();
    assert_eq!(
        session.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    session.stop();
    let (session, _events) = VideoSession::connect(&device, Some(&kept), &sender()).unwrap();
    session.stop();
    let state = fake.state();
    let pairings: Vec<_> = state
        .requests
        .iter()
        .filter(|request| request.path() == "/pair-setup")
        .map(|request| request.header("X-Apple-HKP"))
        .collect();
    assert_eq!(pairings, [Some("4"); 6], "M1 and M3, three times");
    assert!(
        state
            .requests
            .iter()
            .filter(|request| !request.path().starts_with("/pair-"))
            .all(|request| request.sealed && request.header("Authorization").is_none())
    );
    drop(state);
    assert!(fake.paired().is_empty(), "nothing kept");
}

/// An AirPlay 2 TV with a password takes no other: not a wrong one when
/// it's checked, nor the one it had before it was changed, which is asked
/// for again.
#[test]
fn an_airplay_2_tv_refusing_a_password_asks_for_it_again() {
    let fake = FakeReceiver::start(Kind::LockedTv { password: "aaa" });
    let device = fake.device();
    let wrong = PasswordPairing::start(&device).and_then(|pairing| pairing.finish("aab"));
    assert!(
        matches!(&wrong, Err(Error::Pairing(why)) if why == "the password is wrong"),
        "{wrong:?}"
    );
    let credentials = PasswordPairing::start(&device)
        .and_then(|pairing| pairing.finish("aaa"))
        .unwrap();
    fake.change_password("bbb");
    assert!(matches!(
        VideoSession::connect(&device, Some(&credentials), &sender()),
        Err(Error::NeedsPassword)
    ));
    let changed = PasswordPairing::start(&device)
        .and_then(|pairing| pairing.finish("bbb"))
        .unwrap();
    let (session, _events) = VideoSession::connect(&device, Some(&changed), &sender()).unwrap();
    session.stop();
}

/// A receiver is given only what it asks for: a TV with a password, still
/// paired with from before it had one, its password; a TV that pairs, a
/// pairing; and one open to everyone, a password from before, nothing.
#[test]
fn a_receiver_is_given_only_what_it_asks_for() {
    let tv = FakeReceiver::start(Kind::Tv { pin: PIN });
    let paired = pair(&tv);
    let with_password = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    assert!(matches!(
        VideoSession::connect(&with_password.device(), Some(&paired), &sender()),
        Err(Error::NeedsPassword)
    ));
    assert!(with_password.state().requests.is_empty(), "no pair-verify");

    let password = Credentials::password("aaa");
    assert!(matches!(
        VideoSession::connect(&tv.device(), Some(&password), &sender()),
        Err(Error::NeedsPin)
    ));
    let open = FakeReceiver::start(Kind::OldTv);
    let (session, _events) =
        VideoSession::connect(&open.device(), Some(&password), &sender()).unwrap();
    session.stop();
    assert!(
        open.state()
            .requests
            .iter()
            .all(|request| request.header("Authorization").is_none())
    );
}

#[test]
fn a_receiver_knows_the_sender_by_its_id() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let sender = sender();
    let (session, _events) =
        VideoSession::connect(&fake.device(), Some(&credentials), &sender).unwrap();
    let setups = setups(&fake);
    assert_eq!(setups[0]["deviceID"].as_string(), Some(sender.id.as_str()));
    assert_eq!(
        setups[0]["macAddress"].as_string(),
        Some(sender.id.as_str())
    );
    let stream = setups[1]["streams"].as_array().unwrap()[0]
        .as_dictionary()
        .unwrap()
        .clone();
    assert_eq!(
        stream["channelID"].as_string(),
        Some(format!("{}-RCS-1", sender.id).as_str())
    );
    session.stop();
}

#[test]
fn a_speaker_doesnt_take_a_url() {
    let fake = FakeReceiver::start(Kind::Speaker);
    assert!(matches!(
        VideoSession::connect(&fake.device(), None, &sender()),
        Err(Error::Protocol(_))
    ));
}

/// Each packet goes as it's due on the stream's clock: the first at once,
/// each after it a packet's time later, none before.
#[test]
fn a_speaker_gets_the_sound_encrypted_and_in_time() {
    let clock = stepped();
    let start = clock.now();
    let fake = FakeReceiver::start_with_clock(Kind::Speaker, clock.clone());
    let device = fake.device();
    assert_eq!(device.pairing(), Pairing::Transient);
    let (mut stream, _events) =
        AudioStream::connect_with_clock(&device, None, &sender(), None, &|_| None, clock.clone())
            .unwrap();
    assert_eq!(stream.latency(), Duration::from_millis(1500));

    // Ten packets and a bit: the bit waits for more.
    let sound = sound(10 * FRAMES_PER_PACKET + 100);
    std::thread::scope(|scope| {
        let writing = scope.spawn(|| stream.write(&sound).unwrap());
        for packet in 0..10 {
            if packet > 0 {
                step_to(&clock, due(start, packet) - Duration::from_nanos(1));
                assert_eq!(fake.state().packets.len(), packet, "none before its time");
                step_to(&clock, due(start, packet));
            }
            assert!(fake.wait_for(|state| state.packets.len() > packet));
            let state = fake.state();
            assert_eq!(state.packets.len(), packet + 1, "none before its time");
            let came = state.packets.values().next_back().map(|sent| sent.at);
            assert_eq!(came, Some(due(start, packet)), "packet {packet}");
        }
        writing.join().unwrap();
    });
    assert_eq!(stream.frames(), sound.len() as u64 / 2);
    assert_eq!(stream.heard_at(0), Some(start + stream.latency()));
    assert_eq!(
        stream.heard_at(10 * FRAMES_PER_PACKET as u64),
        Some(due(start, 10) + stream.latency())
    );

    // The sync comes on a socket of its own.
    assert!(fake.wait_for(|state| state.event_reply.is_some() && !state.syncs.is_empty()));
    let state = fake.state();
    assert_eq!(state.samples(), sound[..10 * FRAMES_PER_PACKET * CHANNELS]);
    assert_eq!(state.packets.keys().next(), Some(&latency(44_100)));
    assert_eq!(
        state.syncs.first().map(|sync| (sync.0, sync.2)),
        Some((0, latency(44_100)))
    );
    let (asked, answer) = state.timing.clone().expect("it asked the time");
    assert_eq!(answer[8..16], asked.to_be_bytes(), "our clock answers");
    assert_eq!(state.event_reply, Some(200));
    assert!(
        state
            .requests
            .iter()
            .all(|request| request.sealed || request.path() == "/pair-setup")
    );
}

#[test]
fn a_speaker_missing_packets_gets_them_again() {
    let clock = stepped();
    let fake = FakeReceiver::start(Kind::Speaker);
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    let start = clock.now();
    write_due(&mut stream, &clock, &sound(4 * FRAMES_PER_PACKET));
    assert!(fake.wait_for(|state| state.packets.len() == 4));
    let seqs: Vec<u16> = fake
        .state()
        .packets
        .values()
        .map(|packet| packet.seq)
        .collect();
    fake.ask_again(seqs[1], 2);
    stream.wait_till_asked();
    step_to(&clock, due(start, 4));
    stream.write(&sound(FRAMES_PER_PACKET)).unwrap();
    assert!(fake.wait_for(|state| state.resent == seqs[1..3]));
}

#[test]
fn a_speakers_volume_and_a_flush() {
    let clock = stepped();
    let fake = FakeReceiver::start(Kind::Speaker);
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    stream.set_volume(0.8, false).unwrap();
    assert_eq!(fake.state().volume_db, -6.0);
    assert!((stream.volume().unwrap() - 0.8).abs() < 1e-4);
    stream.set_volume(0.8, true).unwrap();
    assert_eq!(fake.state().volume_db, -144.0);

    write_due(&mut stream, &clock, &sound(2 * FRAMES_PER_PACKET + 5));
    stream.flush().unwrap();
    assert_eq!(stream.frames(), 0);
    let state = fake.state();
    let flush = state
        .requests
        .iter()
        .find(|request| request.method == "FLUSH")
        .expect("a FLUSH");
    let next = latency(44_100) + 2 * FRAMES_PER_PACKET as u32;
    assert!(
        flush
            .header("RTP-Info")
            .is_some_and(|info| info.ends_with(&format!("rtptime={next}")))
    );
}

#[test]
fn a_receiver_going_away_ends_the_session_at_once() {
    let mut fake = FakeReceiver::start(Kind::Speaker);
    let (stream, mut events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        stepped(),
    )
    .unwrap();
    assert!(fake.wait_for(|state| state.event_reply.is_some()));
    fake.go_away();
    // Its event connection closing says so, with feedback never due.
    assert_eq!(wait(&mut events), Some(Event::Gone));
    stream.stop();
}

#[test]
fn a_session_dropped_without_stopping_lets_go_of_the_receiver() {
    let clock = stepped();
    let fake = FakeReceiver::start(Kind::Speaker);
    let (stream, mut events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    assert!(fake.wait_for(|state| state.event_reply.is_some()));
    assert!(fake.has_clock());

    // Its keepalive waits for feedback's time, which never comes.
    clock.until_waiting(1);
    drop(stream);
    assert_eq!(clock.waiting(), 0);
    // Its threads stopped with it, and the connections they kept closed.
    assert!(
        fake.wait_for(|state| state.closed == state.connections && state.events_closed),
        "the receiver is still held"
    );
    assert!(!fake.has_clock(), "its clock still answers");
    assert_eq!(
        events.try_recv().err(),
        Some(std::sync::mpsc::TryRecvError::Disconnected)
    );
}

#[test]
fn a_session_failing_after_it_connects_lets_go_of_the_receiver() {
    let clock = stepped();
    let fake = FakeReceiver::start(Kind::Speaker);
    // Busy with another sender.
    fake.state().refuse_record = true;
    assert!(
        AudioStream::connect_with_clock(
            &fake.device(),
            None,
            &sender(),
            None,
            &|_| None,
            clock.clone()
        )
        .is_err()
    );
    // Its keepalive, waiting for feedback's time, ended with it.
    assert_eq!(clock.waiting(), 0);
    assert!(
        fake.wait_for(|state| state.connections == 1 && state.closed == 1 && state.events_closed),
        "the receiver is still held"
    );
    assert!(!fake.has_clock(), "its clock still answers");
}

/// A request answered too late fails, and the connection goes with it: the
/// late answer isn't taken for the next request's, which fails at once,
/// and the session ends.
#[test]
fn a_late_answer_isnt_taken_for_the_next_requests() {
    let clock = stepped();
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (mut session, mut events) = VideoSession::connect_with_clock(
        &fake.device(),
        Some(&credentials),
        &sender(),
        clock.clone(),
    )
    .unwrap();
    {
        let mut state = fake.state();
        state.held = Some("/command");
        // Short of its last byte, which would end a read begun in time
        // however late it came.
        state.cut = Some("/command");
    }
    std::thread::scope(|scope| {
        let seeking = scope.spawn(|| session.seek(30.0));
        fake.wait_for(|state| !state.requests("POST", "/command").is_empty());
        clock.step(REPLY_TIMEOUT);
        // Answered once its time is up.
        fake.state().held = None;
        let sought = seeking.join().unwrap();
        assert!(
            matches!(&sought, Err(Error::Io(err))
                if matches!(err.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)),
            "{sought:?}"
        );
    });
    let asked = fake.state().requests.len();
    let info = session.playback_info();
    assert!(info.is_err(), "{info:?}");
    assert_eq!(fake.state().requests.len(), asked, "it asked nothing");
    assert!(
        fake.wait_for(|state| state.closed == state.connections),
        "the connection is still open"
    );
    // Feedback, once it's due, finds it gone.
    clock.step(FEEDBACK);
    assert_eq!(wait(&mut events), Some(Event::Gone));
    session.stop();
}

/// Once the receiver has ended the session, stopping it asks nothing more
/// of it, which could wait on a receiver that's gone.
#[test]
fn a_session_the_receiver_ended_is_stopped_without_asking_it() {
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (session, mut events) =
        VideoSession::connect_with_clock(&fake.device(), Some(&credentials), &sender(), stepped())
            .unwrap();
    assert!(fake.wait_for(|state| state.event_reply.is_some()));
    fake.end_session();
    assert_eq!(wait(&mut events), Some(Event::Gone));
    session.stop();
    let state = fake.state();
    assert!(state.requests("POST", "/stop").is_empty());
    assert!(
        !state
            .requests
            .iter()
            .any(|request| request.method == "TEARDOWN")
    );
}

#[test]
fn a_receiver_refusing_feedback_ends_the_session() {
    let clock = stepped();
    let fake = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = pair(&fake);
    let (session, mut events) = VideoSession::connect_with_clock(
        &fake.device(),
        Some(&credentials),
        &sender(),
        clock.clone(),
    )
    .unwrap();
    fake.state().refuse_feedback = true;
    clock.until_waiting(1);
    clock.step(FEEDBACK);
    assert_eq!(session.clock().now(), clock.now(), "the clock it was given");
    assert_eq!(wait(&mut events), Some(Event::Gone));
    assert_eq!(fake.state().requests("POST", "/feedback").len(), 1);
    session.stop();
}

/// An AirPlay 1 speaker has no event connection and takes no feedback, so
/// it's asked something every so often, and going away while it plays (or
/// closing the connection, as for another sender) ends the session.
#[test]
fn an_airplay_1_speaker_going_away_ends_the_session() {
    let clock = stepped();
    let mut fake = FakeReceiver::start(Kind::OldSpeaker);
    let (mut stream, mut events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    write_due(&mut stream, &clock, &sound(3 * FRAMES_PER_PACKET));
    assert!(fake.wait_for(|state| state.packets.len() == 3));
    fake.go_away();
    // What it's asked once it's due finds it gone.
    clock.until_waiting(1);
    clock.step(FEEDBACK);
    assert_eq!(wait(&mut events), Some(Event::Gone));
    stream.stop();
}

/// Sound to an AirPlay 1 TV with a password needs it; given it, once, the
/// TV plays what it's sent.
#[test]
fn an_airplay_1_tv_with_a_password_plays_sound_once_given_it() {
    let fake = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let device = fake.device();
    assert!(matches!(
        AudioStream::connect(&device, None, &sender()),
        Err(Error::NeedsPassword)
    ));
    let clock = stepped();
    let password = Credentials::password("aaa");
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &device,
        Some(&password),
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    let sound = sound(3 * FRAMES_PER_PACKET);
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 3));
    assert_eq!(fake.state().samples(), sound);
    let given = fake
        .state()
        .requests
        .iter()
        .filter(|request| request.header("Authorization").is_some())
        .count();
    assert_eq!(given, 1);
}

/// An AirPlay 1 speaker that takes ALAC, as an AirPort Express does,
/// gets it.
#[test]
fn an_airplay_1_speaker_gets_plain_sound_in_alac_and_says_its_delay() {
    let fake = FakeReceiver::start(Kind::OldSpeaker);
    fake.state().audio_latency = 11_025;
    let device = fake.device();
    assert!(!device.airplay2());
    assert_eq!(device.pairing(), Pairing::None);
    let clock = stepped();
    let (mut stream, _events) =
        AudioStream::connect_with_clock(&device, None, &sender(), None, &|_| None, clock.clone())
            .unwrap();
    assert_eq!(stream.latency(), Duration::from_millis(1750));
    assert_eq!(stream.format(), Format::ALAC);

    let sound = sound(3 * FRAMES_PER_PACKET);
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 3 && !state.syncs.is_empty()));
    let state = fake.state();
    assert_eq!(state.samples(), sound);
    assert!(
        state
            .packets
            .values()
            .all(|packet| packet.format == Format::ALAC)
    );
    assert!(state.requests.iter().all(|request| !request.sealed));
    let announce = &state.requests[0];
    assert_eq!(announce.method, "ANNOUNCE");
    assert!(String::from_utf8_lossy(&announce.body).contains("a=rtpmap:96 AppleLossless\r\n"));
    let record = state
        .requests
        .iter()
        .find(|request| request.method == "RECORD")
        .expect("a RECORD");
    assert_eq!(record.header("Session"), Some("1"));
}

/// One that takes PCM alone gets the samples as they are.
#[test]
fn an_airplay_1_speaker_that_takes_pcm_alone_gets_it() {
    let fake = FakeReceiver::start(Kind::OldSpeaker);
    let mut device = fake.device();
    device.codecs = vec![0];
    let clock = stepped();
    let (mut stream, _events) =
        AudioStream::connect_with_clock(&device, None, &sender(), None, &|_| None, clock.clone())
            .unwrap();
    assert_eq!(stream.format(), Format::PCM);

    let sound = sound(2 * FRAMES_PER_PACKET);
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 2));
    let state = fake.state();
    assert_eq!(state.samples(), sound);
    let frames: Vec<usize> = state
        .packets
        .values()
        .map(|packet| packet.frame.len())
        .collect();
    assert_eq!(frames, [FRAMES_PER_PACKET * CHANNELS * 2; 2]);
    let announce = String::from_utf8_lossy(&state.requests[0].body).into_owned();
    assert!(announce.contains("a=rtpmap:96 L16/44100/2\r\n"));
}

/// The stream SETUPs it was sent: each one's stream.
fn stream_setups(fake: &FakeReceiver) -> Vec<plist::Dictionary> {
    setups(fake)
        .into_iter()
        .filter_map(|setup| {
            setup
                .get("streams")?
                .as_array()?
                .first()?
                .as_dictionary()
                .cloned()
        })
        .collect()
}

/// `stream`'s `key`, a number.
fn number(stream: &plist::Dictionary, key: &str) -> Option<u64> {
    stream.get(key).and_then(plist::Value::as_unsigned_integer)
}

/// Have `fake` list `formats` for realtime sound, as Shairport Sync does.
fn lists(fake: &FakeReceiver, formats: u64) {
    fake.state().list_formats(formats);
}

/// The best of every format it lists, as an Apple TV lists them.
const EVERY: u64 = 0x3ff_fffc;

/// An AirPlay 2 speaker that lists nothing in `GET /info` goes by `cn`:
/// ALAC where it takes it, as a HomePod does, its SETUP saying so; PCM
/// where it takes that alone.
#[test]
fn an_airplay_2_speaker_that_lists_no_formats_gets_alac_or_the_pcm_it_takes() {
    for (codecs, format, ct, bit) in [
        (None, Format::ALAC, 2, 0x40000),
        (Some(vec![0]), Format::PCM, 1, 0x800),
    ] {
        let fake = FakeReceiver::start(Kind::Speaker);
        let mut device = fake.device();
        if let Some(codecs) = codecs {
            device.codecs = codecs;
        }
        let clock = stepped();
        let (mut stream, _events) = AudioStream::connect_with_clock(
            &device,
            None,
            &sender(),
            None,
            &|_| None,
            clock.clone(),
        )
        .unwrap();
        assert_eq!(stream.format(), format);
        let sound = sound(2 * FRAMES_PER_PACKET);
        write_due(&mut stream, &clock, &sound);
        assert!(fake.wait_for(|state| state.packets.len() == 2));
        assert_eq!(fake.state().samples(), sound, "{format}");
        assert!(
            fake.state()
                .packets
                .values()
                .all(|packet| packet.format == format)
        );
        assert_eq!(fake.state().requests("GET", "/info").len(), 1);
        let setup = stream_setups(&fake).pop().expect("the stream's SETUP");
        assert_eq!(number(&setup, "ct"), Some(ct), "{format}");
        assert_eq!(number(&setup, "audioFormat"), Some(bit), "{format}");
        assert_eq!(number(&setup, "spf"), Some(FRAMES_PER_PACKET as u64));
        assert_eq!(number(&setup, "sr"), Some(44_100));
        stream.stop();
    }
}

/// One that lists every format gets the best: ALAC, 24-bit stereo at 48
/// kHz, its packets smaller than PCM's, timed at 48 kHz, its finest
/// samples kept.
#[test]
fn an_airplay_2_speaker_that_lists_every_format_gets_the_best() {
    let fake = FakeReceiver::start(Kind::Speaker);
    lists(&fake, EVERY);
    let clock = stepped();
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    let best = Format::ALL[0];
    assert_eq!(best.name(), "ALAC/48000/24/2");
    assert_eq!(stream.format(), best);

    let finest = 1.0 / 8_388_608.0;
    let mut sound = sound(2 * FRAMES_PER_PACKET);
    sound[1] = finest;
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 2));
    let state = fake.state();
    assert_eq!(state.samples(), sound);
    let pcm = FRAMES_PER_PACKET * CHANNELS * 3;
    let latency = latency(48_000);
    for (at, (time, packet)) in state.packets.iter().enumerate() {
        assert_eq!(*time, latency + (at * FRAMES_PER_PACKET) as u32);
        assert!(packet.frame.len() < pcm, "{} bytes", packet.frame.len());
    }
    drop(state);
    let setup = stream_setups(&fake).pop().expect("the stream's SETUP");
    assert_eq!(number(&setup, "ct"), Some(2));
    assert_eq!(number(&setup, "audioFormat"), Some(0x20_0000));
    assert_eq!(number(&setup, "sr"), Some(48_000));
    stream.stop();
}

/// One that lists every format but ALAC gets PCM, 24-bit stereo at 48
/// kHz, its packets three bytes a sample, its finest samples kept.
#[test]
fn an_airplay_2_speaker_that_lists_every_pcm_gets_24_bits_at_48_khz() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let alac = Format::ALL
        .iter()
        .filter(|format| format.codec() == Codec::Alac)
        .fold(0, |bits, format| bits | format.audio_format());
    lists(&fake, EVERY & !alac);
    let clock = stepped();
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(
        stream.format(),
        Format::from_name("PCM/48000/24/2").unwrap()
    );
    assert_eq!(stream.latency(), Duration::from_millis(1500));

    let finest = 1.0 / 8_388_608.0;
    let mut sound = sound(2 * FRAMES_PER_PACKET);
    sound[1] = finest;
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 2));
    let state = fake.state();
    assert_eq!(state.samples(), sound);
    let first: Vec<(u32, usize)> = state
        .packets
        .iter()
        .map(|(time, packet)| (*time, packet.frame.len()))
        .collect();
    let latency = latency(48_000);
    assert_eq!(
        first,
        [
            (latency, FRAMES_PER_PACKET * CHANNELS * 3),
            (
                latency + FRAMES_PER_PACKET as u32,
                FRAMES_PER_PACKET * CHANNELS * 3
            )
        ]
    );
    drop(state);
    let setup = stream_setups(&fake).pop().expect("the stream's SETUP");
    assert_eq!(number(&setup, "ct"), Some(1));
    assert_eq!(number(&setup, "audioFormat"), Some(0x20000));
    assert_eq!(number(&setup, "sr"), Some(48_000));
    assert_eq!(number(&setup, "latencyMin"), Some(12_000));
    assert_eq!(number(&setup, "latencyMax"), Some(96_000));
    stream.stop();
}

/// One that lists ALAC alone, as Shairport Sync does, gets ALAC, though
/// its `cn` lists PCM too.
#[test]
fn an_airplay_2_speaker_gets_only_what_it_lists() {
    let fake = FakeReceiver::start(Kind::Speaker);
    lists(&fake, Format::ALAC.audio_format() | (1 << 22));
    let (stream, _events) = AudioStream::connect(&fake.device(), None, &sender()).unwrap();
    assert_eq!(stream.format(), Format::ALAC);
    stream.stop();
}

/// A format it turns down, it's connected to again in the next one down,
/// till one goes; each it turned down, its connection closed.
#[test]
fn a_speaker_that_turns_formats_down_gets_the_next_one_it_takes() {
    let fake = FakeReceiver::start(Kind::Speaker);
    lists(&fake, EVERY);
    fake.state().refuse_formats = Format::ALL[..2].to_vec();
    let tried: Vec<Option<u64>> = Format::ALL[..3]
        .iter()
        .map(|format| Some(format.audio_format()))
        .collect();
    let clock = stepped();
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(stream.format(), Format::ALL[2]);
    let asked: Vec<Option<u64>> = stream_setups(&fake)
        .iter()
        .map(|setup| number(setup, "audioFormat"))
        .collect();
    assert_eq!(asked, tried);
    assert!(fake.wait_for(|state| state.connections == 3 && state.closed == 2));
    assert_eq!(fake.state().requests("GET", "/info").len(), 1, "asked once");

    let sound = sound(FRAMES_PER_PACKET);
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    assert_eq!(fake.state().samples(), sound);
    stream.stop();
}

/// An AirPlay 1 speaker that turns ALAC down gets PCM.
#[test]
fn an_airplay_1_speaker_that_turns_alac_down_gets_pcm() {
    let fake = FakeReceiver::start(Kind::OldSpeaker);
    fake.state().refuse_formats = vec![Format::ALAC];
    let (stream, _events) = AudioStream::connect(&fake.device(), None, &sender()).unwrap();
    assert_eq!(stream.format(), Format::PCM);
    let announced: Vec<bool> = fake
        .state()
        .requests
        .iter()
        .filter(|request| request.method == "ANNOUNCE")
        .map(|announce| String::from_utf8_lossy(&announce.body).contains("L16/44100/2"))
        .collect();
    assert_eq!(announced, [false, true]);
    stream.stop();
}

/// Started from where it played before, it's tried from there down; from
/// below all it lists, from its best.
#[test]
fn a_speaker_started_from_a_format_gets_that_or_the_next_it_lists() {
    for (start, lists_formats, got) in [
        (Format::ALAC, EVERY, Format::ALAC),
        (
            Format::ALL[1],
            EVERY & !Format::ALL[1].audio_format(),
            Format::ALL[2],
        ),
        (Format::PCM, Format::ALAC.audio_format(), Format::ALAC),
    ] {
        let fake = FakeReceiver::start(Kind::Speaker);
        lists(&fake, lists_formats);
        let (stream, _events) = AudioStream::connect_with_clock(
            &fake.device(),
            None,
            &sender(),
            Some(Sound::realtime(start)),
            &|_| None,
            stepped(),
        )
        .unwrap();
        assert_eq!(stream.format(), got, "from {start}");
        assert_eq!(stream_setups(&fake).len(), 1, "from {start}");
        stream.stop();
    }
}

/// One that turns every format down isn't played to: it says why.
#[test]
fn a_speaker_that_turns_every_format_down_is_not_played_to() {
    let fake = FakeReceiver::start(Kind::Speaker);
    lists(
        &fake,
        Format::ALAC.audio_format() | Format::PCM.audio_format(),
    );
    fake.state().refuse_formats = vec![Format::ALAC, Format::PCM];
    let result = AudioStream::connect(&fake.device(), None, &sender());
    assert!(matches!(result, Err(Error::Status { status: 415, .. })));
    assert_eq!(stream_setups(&fake).len(), 2);
    assert!(fake.wait_for(|state| state.connections == 2 && state.closed == 2));
}

/// A speaker that takes neither PCM nor ALAC is told of no stream: an
/// AirPlay 1 one, nothing at all.
#[test]
fn a_speaker_that_takes_neither_pcm_nor_alac_is_refused() {
    let fake = FakeReceiver::start(Kind::OldSpeaker);
    let mut device = fake.device();
    device.codecs = vec![9];
    assert!(matches!(
        AudioStream::connect(&device, None, &sender()),
        Err(Error::Protocol(_))
    ));
    assert!(fake.state().requests.is_empty(), "without a word to it");

    let fake = FakeReceiver::start(Kind::Speaker);
    lists(&fake, 1 << 22);
    let mut device = fake.device();
    device.codecs = vec![9];
    assert!(matches!(
        AudioStream::connect(&device, None, &sender()),
        Err(Error::Protocol(_))
    ));
    assert_eq!(fake.state().requests("GET", "/info").len(), 1);
    assert!(stream_setups(&fake).is_empty(), "no stream");
}

/// What a test's encoder was given: each packet's samples.
type Given = std::sync::Arc<std::sync::Mutex<Vec<Vec<f32>>>>;

/// An encoder that codes each packet as its count of samples, holding
/// back `delay` frames, and fails at packet `fails_at`.
struct Counting {
    given: Given,
    delay: u32,
    fails_at: Option<usize>,
}

impl Encoder for Counting {
    fn encode(&mut self, samples: &[f32]) -> std::result::Result<Vec<u8>, String> {
        let mut given = self.given.lock().unwrap();
        if self.fails_at == Some(given.len()) {
            return Err("out of bits".into());
        }
        given.push(samples.to_vec());
        Ok((samples.len() as u32).to_be_bytes().to_vec())
    }

    fn delay(&self) -> u32 {
        self.delay
    }
}

/// Encoders for AAC that count, telling `given`.
fn counting(given: &Given, fails_at: Option<usize>) -> impl Fn(Format) -> Option<Box<dyn Encoder>> {
    let given = given.clone();
    move |format| {
        (!format.coded_here()).then(|| {
            Box::new(Counting {
                given: given.clone(),
                delay: 960,
                fails_at,
            }) as Box<dyn Encoder>
        })
    }
}

/// A speaker that lists AAC-ELD alone gets it only from a sender that has
/// an encoder for it: its SETUP says so, its packets are 480 frames each,
/// as the encoder coded them, and it's heard the encoder's delay later.
#[test]
fn a_speaker_that_lists_aac_eld_gets_it_coded_by_the_encoder() {
    let fake = FakeReceiver::start(Kind::Speaker);
    lists(&fake, Format::AAC_ELD.audio_format());
    assert!(matches!(
        AudioStream::connect(&fake.device(), None, &sender()),
        Err(Error::Protocol(_))
    ));
    assert!(stream_setups(&fake).is_empty(), "nothing to send it");

    let given = Given::default();
    let clock = stepped();
    let encoders = counting(&given, None);
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &encoders,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(stream.format(), Format::AAC_ELD);
    let setup = stream_setups(&fake).pop().expect("the stream's SETUP");
    assert_eq!(number(&setup, "ct"), Some(8));
    assert_eq!(number(&setup, "audioFormat"), Some(1 << 24));
    assert_eq!(number(&setup, "spf"), Some(480));
    assert_eq!(number(&setup, "sr"), Some(44_100));
    let heard = Duration::from_secs_f64(f64::from(latency(44_100) + 960) / 44_100.0);
    assert_eq!(stream.latency().as_millis(), heard.as_millis());

    let sound = sound(3 * 480);
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 3));
    let state = fake.state();
    let packets: Vec<(u32, Format, Vec<u8>)> = state
        .packets
        .iter()
        .map(|(time, packet)| (*time, packet.format, packet.frame.clone()))
        .collect();
    let start = latency(44_100);
    let coded = 960u32.to_be_bytes().to_vec();
    assert_eq!(
        packets,
        [0, 480, 960].map(|after| (start + after, Format::AAC_ELD, coded.clone()))
    );
    drop(state);
    assert_eq!(given.lock().unwrap().concat(), sound, "stereo, as written");
    stream.stop();
}

/// Mono AAC-ELD is coded from the channels mixed.
#[test]
fn mono_aac_eld_is_coded_from_the_channels_mixed() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let mono = Format::from_name("AAC-ELD/48000/16/1").unwrap();
    lists(&fake, mono.audio_format());
    let given = Given::default();
    let clock = stepped();
    let encoders = counting(&given, None);
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &encoders,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(stream.format(), mono);
    write_due(&mut stream, &clock, &[0.5, 0.25].repeat(480));
    assert_eq!(*given.lock().unwrap(), [vec![0.375; 480]]);
    stream.stop();
}

/// One the encoder fails on isn't written to: it says why.
#[test]
fn sound_the_encoder_fails_on_is_not_sent() {
    let fake = FakeReceiver::start(Kind::Speaker);
    lists(&fake, Format::AAC_ELD.audio_format());
    let given = Given::default();
    let clock = stepped();
    let encoders = counting(&given, Some(1));
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &encoders,
        clock.clone(),
    )
    .unwrap();
    stream.write(&sound(480)).unwrap();
    step_to(&clock, clock.now() + frames(480, 44_100));
    let Err(Error::Protocol(why)) = stream.write(&sound(480)) else {
        panic!("the encoder's failure");
    };
    assert!(why.contains("out of bits"), "{why}");
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    stream.stop();
}

/// Where it lists every format and turns the lossless stereo ones down,
/// AAC-LC in stereo at 48 kHz is next; turning AAC-LC down too, AAC-ELD;
/// each before any mono.
#[test]
fn a_speaker_that_turns_lossless_stereo_down_gets_aac_before_mono() {
    for next in ["AAC-LC/48000/16/2", "AAC-ELD/48000/16/2"] {
        let refused = Format::ALL
            .iter()
            .position(|format| format.name() == next)
            .unwrap();
        let lossless = Format::ALL[..refused]
            .iter()
            .all(|format| format.channels() == 2 && format.coded_here());
        assert!(lossless || next.starts_with("AAC-ELD"), "{next}");
        let fake = FakeReceiver::start(Kind::Speaker);
        lists(
            &fake,
            EVERY
                | Format::from_name("AAC-ELD/48000/16/1")
                    .unwrap()
                    .audio_format(),
        );
        fake.state().refuse_formats = Format::ALL[..refused].to_vec();
        let given = Given::default();
        let encoders = counting(&given, None);
        let (stream, _events) = AudioStream::connect_with_clock(
            &fake.device(),
            None,
            &sender(),
            None,
            &encoders,
            stepped(),
        )
        .unwrap();
        assert_eq!(stream.format(), Format::from_name(next).unwrap());
        assert_eq!(stream_setups(&fake).len(), refused + 1);
        stream.stop();
    }
}

/// A speaker that lists AAC-LC alone gets it from a sender that has an
/// encoder for it: its SETUP says so, and its packets are 1024 frames
/// each, as the encoder coded them.
#[test]
fn a_speaker_that_lists_aac_lc_gets_it_coded_by_the_encoder() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let lc = Format::from_name("AAC-LC/48000/16/2").unwrap();
    lists(&fake, lc.audio_format());
    assert!(matches!(
        AudioStream::connect(&fake.device(), None, &sender()),
        Err(Error::Protocol(_))
    ));

    let given = Given::default();
    let clock = stepped();
    let encoders = counting(&given, None);
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender(),
        None,
        &encoders,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(stream.format(), lc);
    let setup = stream_setups(&fake).pop().expect("the stream's SETUP");
    assert_eq!(number(&setup, "ct"), Some(4));
    assert_eq!(number(&setup, "audioFormat"), Some(1 << 23));
    assert_eq!(number(&setup, "spf"), Some(1024));
    assert_eq!(number(&setup, "sr"), Some(48_000));

    let sound = sound(2 * 1024);
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 2));
    let state = fake.state();
    let packets: Vec<(u32, Format, Vec<u8>)> = state
        .packets
        .iter()
        .map(|(time, packet)| (*time, packet.format, packet.frame.clone()))
        .collect();
    let start = latency(48_000);
    let coded = 2048u32.to_be_bytes().to_vec();
    assert_eq!(
        packets,
        [0, 1024].map(|after| (start + after, lc, coded.clone()))
    );
    drop(state);
    assert_eq!(given.lock().unwrap().concat(), sound);
    stream.stop();
}

/// An AirPlay 1 speaker that takes AAC-LC alone (`cn` 2) is announced it
/// as iOS announces it, with nothing in its `fmtp`, and gets it.
#[test]
fn an_airplay_1_speaker_that_takes_aac_lc_alone_gets_it_announced() {
    let fake = FakeReceiver::start(Kind::OldSpeaker);
    let mut device = fake.device();
    device.codecs = vec![2];
    let given = Given::default();
    let clock = stepped();
    let encoders = counting(&given, None);
    let (mut stream, _events) =
        AudioStream::connect_with_clock(&device, None, &sender(), None, &encoders, clock.clone())
            .unwrap();
    assert_eq!(stream.format(), Format::AAC_LC);
    let announce = fake
        .state()
        .requests
        .iter()
        .find(|request| request.method == "ANNOUNCE")
        .map(|announce| String::from_utf8_lossy(&announce.body).into_owned())
        .expect("an ANNOUNCE");
    assert!(
        announce.contains("a=rtpmap:96 mpeg4-generic/44100/2\r\na=fmtp:96\r\n"),
        "{announce}"
    );
    write_due(&mut stream, &clock, &sound(1024));
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    assert!(
        fake.state()
            .packets
            .values()
            .all(|packet| packet.format == Format::AAC_LC)
    );
    stream.stop();
}

/// An AirPlay 1 speaker that takes AAC-ELD alone (`cn` 3) is announced
/// it as iOS announces it, and gets it.
#[test]
fn an_airplay_1_speaker_that_takes_aac_eld_alone_gets_it_announced() {
    let fake = FakeReceiver::start(Kind::OldSpeaker);
    let mut device = fake.device();
    device.codecs = vec![3];
    let given = Given::default();
    let clock = stepped();
    let encoders = counting(&given, None);
    let (mut stream, _events) =
        AudioStream::connect_with_clock(&device, None, &sender(), None, &encoders, clock.clone())
            .unwrap();
    assert_eq!(stream.format(), Format::AAC_ELD);
    let announce = fake
        .state()
        .requests
        .iter()
        .find(|request| request.method == "ANNOUNCE")
        .map(|announce| String::from_utf8_lossy(&announce.body).into_owned())
        .expect("an ANNOUNCE");
    assert!(
        announce.contains("a=rtpmap:96 mpeg4-generic/44100/2\r\n"),
        "{announce}"
    );
    assert!(
        announce.contains("a=fmtp:96 mode=AAC-eld; constantDuration=480\r\n"),
        "{announce}"
    );
    write_due(&mut stream, &clock, &sound(480));
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    assert!(
        fake.state()
            .packets
            .values()
            .all(|packet| packet.format == Format::AAC_ELD)
    );
    stream.stop();

    assert!(
        matches!(
            AudioStream::connect(&device, None, &sender()),
            Err(Error::Protocol(_))
        ),
        "without an encoder"
    );
}

#[test]
fn an_airplay_1_speaker_that_takes_only_encrypted_sound_gets_it_so() {
    let fake = FakeReceiver::start(Kind::EncryptedSpeaker);
    let device = fake.device();
    assert!(!device.airplay2());
    assert_eq!(device.encryptions, [1]);
    let clock = stepped();
    let (mut stream, _events) =
        AudioStream::connect_with_clock(&device, None, &sender(), None, &|_| None, clock.clone())
            .unwrap();

    // Taken apart with the key the ANNOUNCE gave, the packets are the
    // sound: sent plain, or under another key, they wouldn't be.
    let sound = sound(4 * FRAMES_PER_PACKET);
    let start = clock.now();
    write_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 4));
    assert_eq!(fake.state().samples(), sound);
    let seqs: Vec<u16> = fake
        .state()
        .packets
        .values()
        .map(|packet| packet.seq)
        .collect();
    fake.ask_again(seqs[1], 2);
    stream.wait_till_asked();
    step_to(&clock, due(start, 4));
    stream
        .write(&sound[..FRAMES_PER_PACKET * CHANNELS])
        .unwrap();
    assert!(fake.wait_for(|state| state.resent == seqs[1..3]));

    let state = fake.state();
    let announce = String::from_utf8_lossy(&state.requests[0].body).into_owned();
    let attribute = |name: &str| {
        announce
            .lines()
            .find_map(|line| line.strip_prefix(&format!("a={name}:")))
            .map(str::to_owned)
    };
    // 256 bytes and 16, in base64 with no padding.
    assert_eq!(attribute("rsaaeskey").map(|key| key.len()), Some(342));
    assert_eq!(attribute("aesiv").map(|iv| iv.len()), Some(22));
}

#[test]
fn an_airplay_1_speaker_that_takes_only_fairplay_sound_is_refused() {
    let fake = FakeReceiver::start(Kind::EncryptedSpeaker);
    let mut device = fake.device();
    // FairPlay.
    device.encryptions = vec![3];
    assert!(matches!(
        AudioStream::connect(&device, None, &sender()),
        Err(Error::Protocol(_))
    ));
    assert!(fake.state().requests.is_empty(), "without a word to it");
}
