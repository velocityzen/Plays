use std::io::Write;
use std::net::{Ipv4Addr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use network::events;
use network::http::Message;
use network::lock;
use plist::{Dictionary, Value};

use super::*;
use crate::fake::{FakeReceiver, Kind};
use crate::receiver::Received;
use crate::{AudioStream, Clock, Sender};

/// The table of a test's streams.
#[derive(Default)]
struct Kept(Mutex<Streams>);

impl StreamsKeeper for Kept {
    fn with<T>(&self, act: impl FnOnce(&mut Streams) -> T) -> T {
        act(&mut lock(&self.0))
    }
}

fn remote() -> Remote {
    remote_of(&Arc::default())
}

/// A remote control whose streams `kept` has.
fn remote_of(kept: &Arc<Kept>) -> Remote {
    Remote::start_at(Ipv4Addr::LOCALHOST, Arc::clone(kept)).unwrap()
}

/// Ask `remote` for `path`, as a speaker does, with `token` as its
/// `Active-Remote`, on `stream`: the status it answers.
fn ask_on(stream: &mut TcpStream, remote: &Remote, path: &str, token: &str) -> u16 {
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nActive-Remote: {token}\r\n\r\n",
        remote.port()
    );
    stream.write_all(request.as_bytes()).unwrap();
    Message::read(&mut *stream, false)
        .unwrap()
        .head
        .status()
        .unwrap()
}

/// As `ask_on`, on a connection of its own.
fn ask(remote: &Remote, path: &str, token: &str) -> u16 {
    ask_on(&mut connect(remote), remote, path, token)
}

fn connect(remote: &Remote) -> TcpStream {
    TcpStream::connect((Ipv4Addr::LOCALHOST, remote.port())).unwrap()
}

/// The last SETUP of `requests`.
fn last_setup(requests: &[Received]) -> &Received {
    let mut setups = requests.iter().filter(|request| request.method == "SETUP");
    setups.next_back().expect("a SETUP")
}

#[test]
fn a_dacp_path_names_its_command() {
    for (path, command) in [
        ("/ctrl-int/1/playpause", Command::PlayPause),
        ("/ctrl-int/1/play", Command::Play),
        ("/ctrl-int/1/pause", Command::Pause),
        ("/ctrl-int/1/discrete-pause", Command::Pause),
        ("/ctrl-int/1/stop", Command::Stop),
        ("/ctrl-int/1/nextitem", Command::Next),
        ("/ctrl-int/1/previtem", Command::Previous),
        ("/ctrl-int/1/beginff", Command::FastForward),
        ("/ctrl-int/1/beginrew", Command::Rewind),
        ("/ctrl-int/1/playresume", Command::Resume),
        ("/ctrl-int/1/volumeup", Command::VolumeUp),
        ("/ctrl-int/1/volumedown", Command::VolumeDown),
        ("/ctrl-int/1/mutetoggle", Command::MuteToggle),
        (
            "/ctrl-int/1/setproperty?dacp.playingtime=61500",
            Command::Seek(Duration::from_millis(61_500)),
        ),
    ] {
        assert_eq!(Command::of_dacp(path), Some(command), "{path}");
    }
}

/// What's no command, or one it only tells, asks for nothing.
#[test]
fn a_dacp_path_that_names_no_command_asks_for_nothing() {
    for path in [
        "/ctrl-int/1/shuffle_songs",
        "/ctrl-int/1/setproperty?dmcp.device-volume=-15.000000",
        "/ctrl-int/1/setproperty?dacp.playingtime=-5",
        "/ctrl-int/1/setproperty?dacp.playingtime=soon",
        "/ctrl-int/1/",
        "/ctrl-int/2/playpause",
        "/playpause",
        "",
    ] {
        assert_eq!(Command::of_dacp(path), None, "{path}");
    }
}

/// A MediaRemote command as a receiver sends it: its code, its number, or
/// both, and its `params`.
fn media_remote(code: Option<&str>, number: Option<Value>, params: &[(&str, Value)]) -> Dictionary {
    let mut command = Dictionary::new();
    command.insert("type".into(), "sendMediaRemoteCommand".into());
    if let Some(code) = code {
        command.insert("value".into(), code.into());
    }
    if let Some(number) = number {
        command.insert("modernMediaRemoteCommand".into(), number);
    }
    if !params.is_empty() {
        let params: Dictionary = params
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        command.insert("params".into(), Value::Dictionary(params));
    }
    command
}

#[test]
fn a_media_remote_command_is_named_by_its_code_or_its_number() {
    let at = |seconds: f64| [("kMRMediaRemoteOptionPlaybackPosition", Value::Real(seconds))];
    let by = |seconds: f64| [("kMRMediaRemoteOptionSkipInterval", Value::Real(seconds))];
    let secs = Duration::from_secs_f64;
    for (code, number, params, command) in [
        ("play", 0, &[][..], Command::Play),
        ("paus", 1, &[], Command::Pause),
        ("plps", 2, &[], Command::PlayPause),
        ("stop", 3, &[], Command::Stop),
        ("nitm", 4, &[], Command::Next),
        ("pitm", 5, &[], Command::Previous),
        ("bffd", 8, &[], Command::FastForward),
        ("plrs", 9, &[], Command::Resume),
        ("brwd", 10, &[], Command::Rewind),
        ("plrs", 11, &[], Command::Resume),
        ("skpf", 17, &by(15.0), Command::SkipForward(secs(15.0))),
        ("skpb", 18, &by(30.0), Command::SkipBack(secs(30.0))),
        ("spos", 24, &at(61.5), Command::Seek(secs(61.5))),
    ] {
        let as_code = media_remote(Some(code), None, params);
        assert_eq!(Command::of_media_remote(&as_code), Some(command), "{code}");
        let as_text = media_remote(None, Some(number.to_string().into()), params);
        assert_eq!(
            Command::of_media_remote(&as_text),
            Some(command),
            "{number}"
        );
        let as_number = media_remote(None, Some(Value::Integer(number.into())), params);
        assert_eq!(
            Command::of_media_remote(&as_number),
            Some(command),
            "{number}"
        );
        let as_both = media_remote(Some(code), Some(number.to_string().into()), params);
        assert_eq!(Command::of_media_remote(&as_both), Some(command), "{code}");
    }
    let louder = media_remote(Some("vlup"), None, &[]);
    assert_eq!(Command::of_media_remote(&louder), Some(Command::VolumeUp));
    let quieter = media_remote(Some("vldn"), None, &[]);
    assert_eq!(
        Command::of_media_remote(&quieter),
        Some(Command::VolumeDown)
    );
    let whole = media_remote(
        Some("spos"),
        None,
        &[(
            "kMRMediaRemoteOptionPlaybackPosition",
            Value::Integer(90.into()),
        )],
    );
    assert_eq!(
        Command::of_media_remote(&whole),
        Some(Command::Seek(secs(90.0)))
    );
}

/// What it doesn't take, a seek or a skip with no time it can go by, and
/// what a speaker only tells, ask for nothing.
#[test]
fn a_media_remote_command_it_doesnt_take_asks_for_nothing() {
    let at = |seconds: Value| [("kMRMediaRemoteOptionPlaybackPosition", seconds)];
    let by = |seconds: Value| [("kMRMediaRemoteOptionSkipInterval", seconds)];
    let volume = [("kMRMediaRemoteOptionVolume", Value::Real(0.5))];
    for command in [
        media_remote(Some("dvlc"), None, &volume),
        media_remote(Some("shtg"), None, &[]),
        media_remote(None, Some("26".into()), &[]),
        media_remote(None, Some("many".into()), &[]),
        media_remote(None, None, &[]),
        media_remote(Some("spos"), None, &[]),
        media_remote(Some("spos"), None, &at(Value::Real(-1.0))),
        media_remote(Some("spos"), None, &at(Value::Real(f64::NAN))),
        media_remote(Some("spos"), None, &at(Value::Real(1e12))),
        media_remote(Some("spos"), None, &at("soon".into())),
        media_remote(Some("skpf"), None, &[]),
        media_remote(Some("skpf"), None, &by(Value::Real(0.0))),
        media_remote(Some("skpb"), None, &by(Value::Real(-15.0))),
        media_remote(None, Some("24".into()), &[]),
    ] {
        assert_eq!(Command::of_media_remote(&command), None, "{command:?}");
    }
}

/// The volume a speaker was set to on the speaker itself comes in dB or of
/// 100 by DACP, and from 0 to 1 as MediaRemote has it, in its `params` or
/// beside them.
#[test]
fn a_speaker_tells_the_volume_it_was_set_to() {
    for (query, volume) in [
        ("dmcp.device-volume=-15.0000", 0.5),
        ("dmcp.device-volume=0.0000", 1.0),
        ("dmcp.device-volume=6", 1.0),
        ("dmcp.device-volume=-144.0000", 0.0),
        ("dmcp.volume=25.0000", 0.25),
        ("dmcp.volume=250", 1.0),
        ("dmcp.volume=-3", 0.0),
    ] {
        let path = format!("/ctrl-int/1/setproperty?{query}");
        assert_eq!(Event::of_dacp(&path), Some(Event::Volume(volume)), "{path}");
    }
    let real = Value::Real(0.5);
    let in_params = media_remote(Some("dvlc"), None, &[("volume", real.clone())]);
    let mut beside = media_remote(Some("dvlc"), None, &[]);
    beside.insert("volume".into(), real);
    for told in [in_params, beside] {
        assert_eq!(Event::of_media_remote(&told), Some(Event::Volume(0.5)));
    }
    let full = media_remote(Some("dvlc"), None, &[("volume", Value::Integer(1.into()))]);
    assert_eq!(Event::of_media_remote(&full), Some(Event::Volume(1.0)));
}

/// A volume that's no number, or past what there is, tells nothing: it's
/// never taken as full.
#[test]
fn a_volume_that_is_none_tells_nothing() {
    for query in [
        "dmcp.device-volume=loud",
        "dmcp.device-volume=NaN",
        "dmcp.device-volume=inf",
        "dmcp.device-volume=",
        "dmcp.device-volume",
        "dmcp.volume=NaN",
        "dmcp.device-prevent-playback=1",
    ] {
        let path = format!("/ctrl-int/1/setproperty?{query}");
        assert_eq!(Event::of_dacp(&path), None, "{path}");
    }
    for volume in [
        Value::Real(f64::NAN),
        Value::Real(1.5),
        Value::Real(-0.1),
        "loud".into(),
    ] {
        let told = media_remote(Some("dvlc"), None, &[("volume", volume)]);
        assert_eq!(Event::of_media_remote(&told), None, "{told:?}");
    }
    assert_eq!(
        Event::of_media_remote(&media_remote(Some("dvlc"), None, &[])),
        None
    );
}

/// Receivers find it by its id: `iTunes_Ctrl_` and the id, which each
/// request names, at the port it takes requests at.
#[test]
fn the_remote_control_is_advertised_by_its_id() {
    let remote = remote();
    let service = remote.service();
    assert_eq!(service.kind, "_dacp._tcp.local.");
    assert_eq!(service.instance, format!("iTunes_Ctrl_{}", remote.id()));
    assert_eq!(service.port, remote.port());
    assert_eq!(remote.id().len(), 16);
    assert!(
        service.txt.contains(&("DbId".to_owned(), remote.id())),
        "{service:?}"
    );
}

/// A speaker asking with its stream's token is answered, and what it asks
/// goes to that stream alone, request after request on one connection.
#[test]
fn a_speaker_asking_with_its_streams_token_reaches_that_stream() {
    let remote = remote();
    let (events, mut heard) = events::events();
    let (others, mut other_heard) = events::events();
    let listening = remote.listen(events);
    let _other = remote.listen(others);
    let token = listening.token.to_string();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, remote.port())).unwrap();
    assert_eq!(
        ask_on(&mut stream, &remote, "/ctrl-int/1/playpause", &token),
        204
    );
    assert_eq!(
        ask_on(&mut stream, &remote, "/ctrl-int/1/nextitem", &token),
        204
    );
    assert_eq!(heard.try_recv(), Ok(Event::Command(Command::PlayPause)));
    assert_eq!(heard.try_recv(), Ok(Event::Command(Command::Next)));
    assert!(other_heard.try_recv().is_err(), "the other stream heard it");
}

/// What it doesn't take is answered, and goes nowhere.
#[test]
fn a_speaker_asking_for_what_is_no_command_is_answered_and_nothing_is_done() {
    let remote = remote();
    let (events, mut heard) = events::events();
    let listening = remote.listen(events);
    let token = listening.token.to_string();
    let path = "/ctrl-int/1/setproperty?dmcp.device-prevent-playback=1";
    assert_eq!(ask(&remote, path, &token), 204);
    assert!(heard.try_recv().is_err());
}

/// The volume a speaker was set to goes to its stream too.
#[test]
fn a_speaker_telling_its_volume_reaches_its_stream() {
    let remote = remote();
    let (events, mut heard) = events::events();
    let listening = remote.listen(events);
    let token = listening.token.to_string();
    let path = "/ctrl-int/1/setproperty?dmcp.device-volume=-15.000000";
    assert_eq!(ask(&remote, path, &token), 204);
    assert_eq!(heard.try_recv(), Ok(Event::Volume(0.5)));
}

/// One asking with no stream's token, a token that's no number, or none,
/// is turned away, and nothing hears it.
#[test]
fn a_speaker_asking_without_a_streams_token_is_turned_away() {
    let remote = remote();
    let (events, mut heard) = events::events();
    let listening = remote.listen(events);
    let other = listening.token.wrapping_add(1).to_string();
    assert_eq!(ask(&remote, "/ctrl-int/1/pause", &other), 403);
    assert_eq!(ask(&remote, "/ctrl-int/1/pause", "pause"), 403);
    assert_eq!(ask(&remote, "/ctrl-int/1/pause", ""), 403);
    assert!(heard.try_recv().is_err());
}

/// The table has each stream by a token of its own, never 0, till it ends;
/// another remote control's streams aren't in it.
#[test]
fn the_table_has_the_tokens_of_the_streams_there_are() {
    let (kept, other) = (Arc::new(Kept::default()), Arc::new(Kept::default()));
    let tokens = |kept: &Kept| {
        let mut tokens: Vec<u32> = kept.with(|streams| streams.tokens().collect());
        tokens.sort_unstable();
        tokens
    };
    let (remote, others) = (remote_of(&kept), remote_of(&other));
    assert!(tokens(&kept).is_empty());
    let asking: Vec<Asking> = (0..20).map(|_| remote.listen(events::events().0)).collect();
    let _elsewhere = others.listen(events::events().0);
    let mut given: Vec<u32> = asking.iter().map(|asking| asking.token).collect();
    given.sort_unstable();
    given.dedup();
    assert_eq!(given.len(), 20, "one token twice");
    assert!(!given.contains(&0));
    assert_eq!(tokens(&kept), given);
    assert_eq!(tokens(&other).len(), 1);
    drop(asking);
    assert!(tokens(&kept).is_empty());
    assert_eq!(tokens(&other).len(), 1);
}

/// A stream ended, its speaker is turned away.
#[test]
fn a_speaker_whose_stream_ended_is_turned_away() {
    let remote = remote();
    let (events, _heard) = events::events();
    let listening = remote.listen(events);
    let token = listening.token.to_string();
    drop(listening);
    assert_eq!(ask(&remote, "/ctrl-int/1/pause", &token), 403);
}

/// Turned away, a connection is closed: kept open, it'd hold a place.
#[test]
fn a_connection_turned_away_is_closed() {
    let remote = remote();
    let mut stream = connect(&remote);
    assert_eq!(ask_on(&mut stream, &remote, "/ctrl-int/1/pause", "1"), 403);
    assert!(Message::read(&mut stream, false).is_err(), "still open");
    let mut stream = connect(&remote);
    stream.write_all(b"pause\r\n\r\n").unwrap();
    let answer = Message::read(&mut stream, false).unwrap();
    assert_eq!(answer.head.status(), Some(403));
    assert!(Message::read(&mut stream, false).is_err(), "still open");
}

/// A request is to come whole within `IDLE` of the last answer, or of when
/// its connection was taken.
#[test]
fn a_connection_that_sends_no_whole_request_in_time_is_closed() {
    let clock = Clock::stepped(Instant::now());
    let remote =
        Remote::start_with_clock(Ipv4Addr::LOCALHOST, Arc::<Kept>::default(), clock.clone())
            .unwrap();
    let (events, _heard) = events::events();
    let listening = remote.listen(events);
    let token = listening.token.to_string();
    let mut stream = connect(&remote);
    clock.until_deadlines(1);
    for _ in 0..3 {
        clock.step(IDLE - Duration::from_secs(1));
        assert_eq!(
            ask_on(&mut stream, &remote, "/ctrl-int/1/play", &token),
            204
        );
    }
    stream
        .write_all(b"GET /ctrl-int/1/play HTTP/1.1\r\n")
        .unwrap();
    clock.step(IDLE);
    // What comes after it's over wakes the read that waits, or is refused.
    let _ = stream.write_all(b"Host: speaker\r\n");
    assert!(Message::read(&mut stream, false).is_err(), "answered");
}

#[test]
fn a_device_has_no_more_than_its_share_of_connections() {
    let remote = remote();
    let (events, _heard) = events::events();
    let listening = remote.listen(events);
    let token = listening.token.to_string();
    let asks =
        |stream: &mut TcpStream, token: &str| ask_on(stream, &remote, "/ctrl-int/1/play", token);
    let mut open: Vec<TcpStream> = (0..LIMITS.from_one).map(|_| connect(&remote)).collect();
    for stream in &mut open {
        assert_eq!(asks(stream, &token), 204);
    }
    let mut more = connect(&remote);
    assert!(Message::read(&mut more, false).is_err(), "one too many");
    for stream in &mut open {
        assert_eq!(asks(stream, &token), 204, "those open go on");
    }
    // One closed leaves its place to another.
    let mut closed = open.pop().unwrap();
    assert_eq!(asks(&mut closed, "0"), 403);
    assert!(Message::read(&mut closed, false).is_err());
    assert_eq!(asks(&mut connect(&remote), &token), 204);
}

/// Dropped, it closes the connections open, and takes no more.
#[test]
fn a_remote_control_dropped_closes_its_connections() {
    let remote = remote();
    let (events, _heard) = events::events();
    let listening = remote.listen(events);
    let token = listening.token.to_string();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, remote.port())).unwrap();
    assert_eq!(
        ask_on(&mut stream, &remote, "/ctrl-int/1/play", &token),
        204
    );
    let port = remote.port();
    drop(remote);
    assert!(Message::read(&mut stream, false).is_err(), "still open");
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
}

/// A stream's requests name the remote control and the stream's token;
/// the speaker asking with them reaches the stream's events.
#[test]
fn a_speaker_asks_the_stream_by_what_its_requests_name() {
    let remote = Arc::new(remote());
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start_with_clock(Kind::Speaker, clock.clone());
    let sender = Sender::new("Plays test").with_remote(Arc::clone(&remote));
    let (_stream, mut events) =
        AudioStream::connect_with_clock(&fake.device(), None, &sender, None, &|_| None, clock)
            .unwrap();
    let state = fake.state();
    let setup = last_setup(&state.requests);
    assert_eq!(setup.header("DACP-ID"), Some(remote.id().as_str()));
    let token = setup.header("Active-Remote").unwrap().to_owned();
    drop(state);
    assert_eq!(ask(&remote, "/ctrl-int/1/previtem", &token), 204);
    assert_eq!(events.try_recv(), Ok(Event::Command(Command::Previous)));
}

/// A stream with no remote control names one of its own, which nothing
/// answers at.
#[test]
fn a_stream_with_no_remote_control_names_none_that_answers() {
    let remote = remote();
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start_with_clock(Kind::Speaker, clock.clone());
    let (_stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &Sender::new("Plays test"),
        None,
        &|_| None,
        clock,
    )
    .unwrap();
    let state = fake.state();
    let setup = last_setup(&state.requests);
    assert_ne!(setup.header("DACP-ID"), Some(remote.id().as_str()));
    let token = setup.header("Active-Remote").unwrap().to_owned();
    drop(state);
    assert_eq!(ask(&remote, "/ctrl-int/1/play", &token), 403);
}
