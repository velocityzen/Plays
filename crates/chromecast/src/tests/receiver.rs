//! The receiver by what senders are told: launching, loading and driving
//! what it plays, two of them at once, what's no command or no message,
//! and going away.

use std::io::Read;
use std::net::{Ipv4Addr, TcpStream};
use std::time::Instant;

use network::sync::{Changing, Watched};

use super::*;
use crate::device::{Device, Record};
use crate::media::TextTrackStyle;
use crate::session::{HEARTBEAT_EVERY, SILENCE};
use crate::tests::film;
use crate::{Error, Event, Load, Session};

/// What it was told and what it heard, and what it says it does.
struct Doing {
    told: Vec<Told>,
    heard: Vec<Heard>,
    playback: Playback,
    volume: Volume,
    /// Whether it does nothing it's told.
    refuses: bool,
}

impl Owner for Doing {
    fn told(&mut self, told: Told) -> Result<(), Refused> {
        if self.refuses {
            return Err(Refused);
        }
        match &told {
            Told::Load(loaded) => {
                self.playback.state = PlayerState::Buffering;
                self.playback.position = loaded.start;
            }
            Told::Play => self.playback.state = PlayerState::Playing,
            Told::Pause => self.playback.state = PlayerState::Paused,
            Told::Seek(to) => self.playback.position = *to,
            Told::Volume(volume) => self.volume = *volume,
            Told::Stop => self.playback.state = PlayerState::Idle(None),
            Told::Tracks { .. } | Told::StreamVolume(_) => {}
        }
        self.told.push(told);
        Ok(())
    }

    fn playback(&self) -> Playback {
        self.playback
    }

    fn volume(&self) -> Volume {
        self.volume
    }

    fn heard(&mut self, heard: Heard) {
        self.heard.push(heard);
    }
}

/// Whether an answer is late.
#[derive(PartialEq)]
enum Late {
    No,
    /// The next is.
    Next,
    /// One is, till a test says otherwise.
    Waits,
}

/// What a test holds of a receiver: its core, and whether answers are late.
struct Kept {
    core: Watched<Core<Doing>>,
    late: Watched<Late>,
}

impl Kept {
    fn core(&self) -> Changing<'_, Core<Doing>> {
        self.core.lock()
    }
}

impl Keeper for Kept {
    type Owner = Doing;

    fn with<T>(&self, act: impl FnOnce(&mut Core<Doing>) -> T) -> T {
        act(&mut self.core())
    }

    fn deliver(&self) {
        let mut late = self.late.lock();
        if *late == Late::Next {
            *late = Late::Waits;
            drop(late);
            drop(self.late.wait_until(|late| *late != Late::Waits));
        }
    }
}

/// A TV on this computer alone, its heartbeat by `clock`.
fn start_by(clock: Clock) -> (Receiver, Arc<Kept>) {
    let kept = Arc::new(Kept {
        core: Watched::new(Core::new(Doing {
            told: Vec::new(),
            heard: Vec::new(),
            playback: Playback {
                state: PlayerState::Idle(None),
                position: 0.0,
                duration: None,
            },
            volume: Volume {
                level: 0.5,
                muted: false,
            },
            refuses: false,
        })),
        late: Watched::new(Late::No),
    });
    let config = Config {
        id: "0123456789abcdef0123456789abcdef".into(),
        model: "Google TV Streamer".into(),
        capabilities: Capabilities(Capabilities::VIDEO_OUT | Capabilities::AUDIO_OUT),
        certificate: Certificate::new().unwrap(),
        identity: None,
        address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        clock,
    };
    let receiver = Receiver::start(config, Arc::clone(&kept)).unwrap();
    (receiver, kept)
}

/// As `start_by`, with no heartbeat however long the test takes.
fn start() -> (Receiver, Arc<Kept>) {
    start_by(Clock::stepped(Instant::now()))
}

/// The device as it's found.
fn device(receiver: &Receiver, name: &str) -> Device {
    let service = receiver.service(name);
    let record = Record {
        instance: service.instance,
        addresses: vec![receiver.address().ip()],
        port: service.port,
        txt: service.txt.into_iter().collect(),
    };
    Device::from_record(&record).unwrap()
}

/// A sender, by what goes over its connection.
struct Remote {
    outgoing: Outgoing,
    channel: Channel,
    requests: u64,
}

impl Remote {
    /// One connected to the platform.
    fn connect(receiver: &Receiver) -> Self {
        let clock = Clock::stepped(Instant::now());
        let (outgoing, channel, _) =
            Channel::connect_with_clock(&[receiver.address()], &clock).unwrap();
        let mut remote = Self {
            outgoing,
            channel,
            requests: 0,
        };
        remote.link(PLATFORM);
        assert_eq!(kind(&remote.next().unwrap()), "PING");
        remote
    }

    fn say(&mut self, to: &str, namespace: &str, payload: &Value) {
        self.send(CastMessage::json("sender-7", to, namespace, payload).frame());
    }

    /// Send `frame`, for no time at all: it's taken at once.
    fn send(&mut self, frame: Vec<u8>) {
        self.outgoing.send_frame(frame).unwrap();
        let now = self.channel.clock().now();
        assert!(self.channel.pause(now).unwrap());
    }

    fn link(&mut self, to: &str) {
        self.say(to, CONNECTION, &json!({"type": "CONNECT"}));
    }

    /// What it's told next; none once it's closed.
    fn next(&mut self) -> Option<Value> {
        match self.channel.next(None) {
            Ok(Came::Message(message)) => Some(message.payload()),
            _ => None,
        }
    }

    /// What it's told next of this type.
    fn told(&mut self, of: &str) -> Value {
        loop {
            let payload = self.next().unwrap();
            if kind(&payload) == of {
                return payload;
            }
        }
    }

    /// The answer to a request.
    fn ask(&mut self, to: &str, namespace: &str, mut payload: Value) -> Value {
        self.requests += 1;
        payload["requestId"] = self.requests.into();
        self.say(to, namespace, &payload);
        loop {
            let payload = self.next().unwrap();
            if payload["requestId"] == self.requests {
                return payload;
            }
        }
    }

    /// All it's told till it has an answer to a ping.
    fn rest(&mut self) -> Vec<Value> {
        self.say(PLATFORM, HEARTBEAT, &json!({"type": "PING"}));
        let mut rest = Vec::new();
        loop {
            let payload = self.next().unwrap();
            if kind(&payload) == "PONG" {
                return rest;
            }
            rest.push(payload);
        }
    }

    /// Launch the app, and connect to it: its transport.
    fn launch(&mut self) -> String {
        let launch = json!({"type": "LAUNCH", "appId": DEFAULT_MEDIA_RECEIVER});
        let status = self.ask(PLATFORM, RECEIVER, launch);
        let app = &status["status"]["applications"][0];
        let transport = app["transportId"].as_str().unwrap().to_owned();
        self.link(&transport);
        transport
    }

    /// Load the film: its media session.
    fn load(&mut self, transport: &str) -> u64 {
        let load = json!({"type": "LOAD", "media": film().json(None)});
        let status = self.ask(transport, MEDIA, load);
        status["status"][0]["mediaSessionId"].as_u64().unwrap()
    }
}

fn told(kept: &Kept) -> Vec<Told> {
    std::mem::take(&mut kept.core().owner.told)
}

/// Wait till the `id`th sender is heard to be gone.
fn until_gone(kept: &Kept, id: u64) {
    let gone = Heard::Gone { id };
    drop(
        kept.core
            .wait_until(|core| core.owner.heard.contains(&gone)),
    );
}

/// A sender's session, as Plays has one: connected, launched and loaded,
/// each told to its owner as it's done.
#[test]
fn a_session_connects_launches_and_loads() {
    let (receiver, kept) = start();
    let mut session = Session::connect(&device(&receiver, "TV"), None).unwrap();
    let style = TextTrackStyle::default();
    let load = Load {
        start: 12.5,
        autoplay: false,
        active_tracks: vec![1],
        style: Some(style.clone()),
    };
    let status = session.load(&film(), &load).unwrap();
    assert_eq!(status.state, PlayerState::Buffering);
    assert_eq!(status.position, 12.5);
    assert_eq!(status.duration, film().duration, "as the sender said");
    assert_eq!(status.active_tracks, [1]);
    assert_eq!(
        told(&kept),
        [Told::Load(Box::new(Loaded {
            media_session: status.media_session,
            media: film(),
            said: film().json(Some(&style)),
            start: 12.5,
            autoplay: false,
            active_tracks: vec![1],
        }))]
    );
    let core = kept.core();
    let heard: Vec<&Heard> = (core.owner.heard.iter())
        .filter(|heard| !matches!(heard, Heard::Message(_)))
        .collect();
    let app = App {
        session: "session-1".into(),
        transport: "transport-1".into(),
    };
    let from = IpAddr::from(Ipv4Addr::LOCALHOST);
    assert_eq!(
        heard,
        [&Heard::Connected { id: 1, at: from }, &Heard::Launched(app)]
    );
}

/// Each command goes to its owner, and is answered with what that does.
#[test]
fn what_a_sender_asks_its_owner_is_told_and_does() {
    let (receiver, kept) = start();
    let mut session = Session::connect(&device(&receiver, "TV"), None).unwrap();
    session.load(&film(), &Load::default()).unwrap();
    told(&kept);
    assert_eq!(session.play().unwrap().state, PlayerState::Playing);
    assert_eq!(session.pause().unwrap().state, PlayerState::Paused);
    assert_eq!(session.seek(60.0).unwrap().position, 60.0);
    kept.core().owner.playback.duration = Some(5401.5);
    let status = session.status().unwrap().unwrap();
    assert_eq!(status.duration, Some(5401.5), "as its owner found");
    session.set_volume(0.3).unwrap();
    session.set_muted(true).unwrap();
    assert_eq!(
        told(&kept)[..3],
        [Told::Play, Told::Pause, Told::Seek(60.0)]
    );
    session.stop();
    assert_eq!(told(&kept).last(), Some(&Told::Stop), "its app closed");
}

#[test]
fn volumes_are_the_device_s_and_the_stream_s_apart() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let set = json!({"type": "SET_VOLUME", "volume": {"level": 0.3}});
    let status = remote.ask(PLATFORM, RECEIVER, set);
    assert_eq!(status["status"]["volume"]["level"], 0.3);
    assert_eq!(status["status"]["volume"]["muted"], false);
    let app = remote.launch();
    let id = remote.load(&app);
    let mute = json!({"type": "SET_VOLUME", "mediaSessionId": id, "volume": {"muted": true}});
    let status = remote.ask(&app, MEDIA, mute);
    let volume = |level, muted| Volume { level, muted };
    assert_eq!(
        status["status"][0]["volume"],
        json!({"level": 1.0, "muted": true})
    );
    let loud = json!({"type": "SET_VOLUME", "volume": {"level": 7}});
    let status = remote.ask(PLATFORM, RECEIVER, loud);
    assert_eq!(status["status"]["volume"]["level"], 1.0, "no louder");
    let told = told(&kept);
    assert_eq!(told[0], Told::Volume(volume(0.3, false)));
    assert_eq!(told[2], Told::StreamVolume(volume(1.0, true)));
    assert_eq!(told[3], Told::Volume(volume(1.0, false)));
    for (to, namespace) in [(PLATFORM, RECEIVER), (app.as_str(), MEDIA)] {
        let nothing = json!({"type": "SET_VOLUME", "mediaSessionId": id, "volume": {}});
        let refused = remote.ask(to, namespace, nothing);
        assert_eq!(kind(&refused), "INVALID_REQUEST", "of nothing");
    }
}

#[test]
fn a_seek_plays_or_pauses_as_it_says() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let app = remote.launch();
    let id = remote.load(&app);
    told(&kept);
    let mut seek = |resume: Value| {
        let seek = json!({
            "type": "SEEK",
            "mediaSessionId": id,
            "currentTime": 30,
            "resumeState": resume,
        });
        let status = remote.ask(&app, MEDIA, seek);
        assert_eq!(status["status"][0]["currentTime"], 30.0);
        told(&kept)
    };
    assert_eq!(seek(Value::Null), [Told::Seek(30.0)]);
    assert_eq!(
        seek("PLAYBACK_START".into()),
        [Told::Seek(30.0), Told::Play]
    );
    assert_eq!(
        seek("PLAYBACK_PAUSE".into()),
        [Told::Seek(30.0), Told::Pause]
    );
    let before = json!({"type": "SEEK", "mediaSessionId": id, "currentTime": -5});
    let status = remote.ask(&app, MEDIA, before);
    assert_eq!(status["status"][0]["currentTime"], 0.0);
}

#[test]
fn tracks_are_shown_as_asked_and_looking_as_asked() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let app = remote.launch();
    let id = remote.load(&app);
    told(&kept);
    let style = TextTrackStyle::default().json();
    let mut edit = |asked: Value| {
        let mut edit = json!({"type": "EDIT_TRACKS_INFO", "mediaSessionId": id});
        edit.as_object_mut()
            .unwrap()
            .extend(asked.as_object().unwrap().clone());
        remote.ask(&app, MEDIA, edit)["status"][0].clone()
    };
    assert_eq!(
        edit(json!({"activeTrackIds": [1]}))["activeTrackIds"],
        json!([1])
    );
    let status = edit(json!({"textTrackStyle": style}));
    assert_eq!(status["activeTrackIds"], json!([1]), "shown still");
    assert_eq!(status["media"]["textTrackStyle"], style);
    assert_eq!(
        edit(json!({"activeTrackIds": []}))["activeTrackIds"],
        json!([])
    );
    let tracks = |active: &[u32], style: Option<&Value>| Told::Tracks {
        active: active.to_vec(),
        style: style.cloned(),
    };
    assert_eq!(
        told(&kept),
        [
            tracks(&[1], None),
            tracks(&[1], Some(&style)),
            tracks(&[], None)
        ]
    );
}

/// What its owner does of its own accord, every sender is told, the one
/// that loaded it too, and once.
#[test]
fn what_its_owner_does_each_sender_is_told_once() {
    let (receiver, kept) = start();
    let mut first = Remote::connect(&receiver);
    let app = first.launch();
    let mut second = Remote::connect(&receiver);
    second.link(&app);
    second.rest();
    first.load(&app);
    assert_eq!(
        second.told("MEDIA_STATUS")["status"][0]["playerState"],
        "BUFFERING"
    );
    // Changed and told in one step.
    let does = |change: &dyn Fn(&mut Playback)| {
        let mut core = kept.core();
        change(&mut core.owner.playback);
        core.changed();
    };
    does(&|playback| playback.state = PlayerState::Playing);
    for remote in [&mut first, &mut second] {
        let status = remote.told("MEDIA_STATUS");
        assert_eq!(status["requestId"], 0);
        assert_eq!(status["status"][0]["playerState"], "PLAYING");
    }
    // Where it is changes all the time, and isn't news.
    does(&|playback| playback.position = 9.0);
    assert_eq!(first.rest(), Vec::<Value>::new());
    assert_eq!(second.rest(), Vec::<Value>::new());
    does(&|playback| playback.state = PlayerState::Idle(Some(IdleReason::Finished)));
    for remote in [&mut first, &mut second] {
        let status = &remote.told("MEDIA_STATUS")["status"][0];
        assert_eq!(status["playerState"], "IDLE");
        assert_eq!(status["idleReason"], "FINISHED");
    }
}

/// What one sender does, the other is told, a seek too, and the one that
/// did it isn't told again.
#[test]
fn what_a_sender_does_the_others_are_told() {
    let (receiver, _kept) = start();
    let mut first = Remote::connect(&receiver);
    let app = first.launch();
    let mut second = Remote::connect(&receiver);
    second.link(&app);
    second.rest();
    let id = first.load(&app);
    second.told("MEDIA_STATUS");
    let seek = json!({"type": "SEEK", "mediaSessionId": id, "currentTime": 30});
    first.ask(&app, MEDIA, seek);
    let status = second.told("MEDIA_STATUS");
    assert_eq!(status["status"][0]["currentTime"], 30.0);
    let volume = json!({"type": "SET_VOLUME", "volume": {"level": 0.25}});
    first.ask(PLATFORM, RECEIVER, volume);
    let status = second.told("RECEIVER_STATUS");
    assert_eq!(status["status"]["volume"]["level"], 0.25);
    assert_eq!(first.rest(), Vec::<Value>::new());

    // Another loaded in its place, it says the first was interrupted.
    let next = second.load(&app);
    assert_ne!(next, id);
    let over = first.told("MEDIA_STATUS");
    assert_eq!(over["status"][0]["mediaSessionId"], id);
    assert_eq!(over["status"][0]["idleReason"], "INTERRUPTED");
    let status = first.told("MEDIA_STATUS");
    assert_eq!(status["status"][0]["mediaSessionId"], next);

    // Stopped, it has nothing loaded, and the app stays.
    let stop = json!({"type": "STOP", "mediaSessionId": next});
    let stopped = second.ask(&app, MEDIA, stop);
    assert_eq!(stopped["status"][0]["idleReason"], "CANCELLED");
    let stopped = first.told("MEDIA_STATUS");
    assert_eq!(stopped["status"][0]["idleReason"], "CANCELLED");
    let status = first.ask(&app, MEDIA, json!({"type": "GET_STATUS"}));
    assert_eq!(status["status"], json!([]));
    let play = json!({"type": "PLAY", "mediaSessionId": next});
    let refused = first.ask(&app, MEDIA, play);
    assert_eq!(refused["reason"], "INVALID_MEDIA_SESSION_ID");
}

/// An answer that's late holds up no other sender, nor what its owner does.
/// What changed since it was made is told after it, so that's what its
/// sender knows last.
#[test]
fn a_late_answer_holds_up_no_other_and_what_changed_since_is_told_after_it() {
    let (receiver, kept) = start();
    let mut first = Remote::connect(&receiver);
    let app = first.launch();
    let mut second = Remote::connect(&receiver);
    second.launch();
    let id = first.load(&app);
    *kept.late.lock() = Late::Next;
    first.say(
        &app,
        MEDIA,
        &json!({"type": "PLAY", "mediaSessionId": id, "requestId": 77}),
    );
    drop(kept.late.wait_until(|late| *late == Late::Waits));
    {
        let mut core = kept.core();
        assert_eq!(core.owner.playback.state, PlayerState::Playing, "done");
        core.owner.playback.state = PlayerState::Paused;
        core.changed();
    }
    let status = second.ask(&app, MEDIA, json!({"type": "GET_STATUS"}));
    assert_eq!(status["status"][0]["playerState"], "PAUSED", "answered");
    *kept.late.lock() = Late::No;
    let said: Vec<(Value, Value)> = (first.rest().into_iter())
        .map(|it| {
            let state = it["status"][0]["playerState"].clone();
            (it["requestId"].clone(), state)
        })
        .collect();
    let answered = said.iter().position(|(request, _)| *request == 77);
    assert_eq!(said[answered.unwrap()].1, "PLAYING", "as it was done");
    let last = said.last().unwrap();
    assert_eq!(*last, (0.into(), "PAUSED".into()), "{said:?}");
}

/// The app is the same for each sender that launches it while it runs.
/// Closed by one, it says so to the others, says and hears nothing more;
/// launched again, it's another.
#[test]
fn the_app_one_sender_closes_is_gone_for_the_others() {
    let (receiver, kept) = start();
    let mut first = Remote::connect(&receiver);
    let app = first.launch();
    let mut second = Remote::connect(&receiver);
    assert_eq!(second.launch(), app, "it runs already");
    first.load(&app);
    let stop = |session: &str| json!({"type": "STOP", "sessionId": session});
    let status = second.ask(PLATFORM, RECEIVER, stop("another"));
    assert_eq!(
        status["status"]["applications"][0]["transportId"], app,
        "another's session stops nothing"
    );
    let status = second.ask(PLATFORM, RECEIVER, stop("session-1"));
    assert_eq!(status["status"]["applications"], json!([]));
    first.told("CLOSE");
    assert_eq!(
        first.told("RECEIVER_STATUS")["status"]["applications"],
        json!([])
    );
    assert_eq!(told(&kept).last(), Some(&Told::Stop));
    assert_eq!(kept.core().owner.heard.last(), Some(&Heard::Closed));
    kept.core()
        .say_to_all(&app, MEDIA, &json!({"type": "MEDIA_STATUS"}));
    first.say(&app, MEDIA, &json!({"type": "GET_STATUS", "requestId": 9}));
    assert_eq!(first.rest(), Vec::<Value>::new(), "not answered");
    assert_ne!(first.launch(), app);
    let launched = (kept.core().owner.heard.iter())
        .filter(|heard| matches!(heard, Heard::Launched(_) | Heard::Closed))
        .count();
    assert_eq!(launched, 3, "launched, closed, launched");
}

/// What's no message, or says nothing it knows, isn't answered, and what
/// comes after it is.
#[test]
fn what_is_no_message_isnt_answered_and_it_serves_on() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    remote.send(vec![0, 0, 0, 3, 0xFF, 0xFF, 0xFF]);
    assert_eq!(remote.rest(), Vec::<Value>::new());
    let mut unread = CastMessage::json("sender-7", PLATFORM, RECEIVER, &Value::Null);
    unread.payload_utf8 = Some("{not json".into());
    remote.send(unread.frame());
    remote.say(PLATFORM, RECEIVER, &json!({"type": "WHAT", "requestId": 1}));
    remote.say(PLATFORM, "urn:x-cast:another", &json!({"type": "PLAY"}));
    let app = remote.launch();
    remote.say(&app, MEDIA, &json!([1, 2]));
    assert_eq!(remote.rest(), Vec::<Value>::new());
    remote.load(&app);
    assert_eq!(told(&kept).len(), 1, "the film");
}

/// One that says it sends more than a message holds is let go of, and the
/// others are served on.
#[test]
fn a_message_past_the_most_closes_the_connection_alone() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let mut another = Remote::connect(&receiver);
    remote.send(vec![0xFF; 8]);
    assert_eq!(remote.next(), None);
    another.launch();
    until_gone(&kept, 1);
}

#[test]
fn what_it_cant_load_or_do_is_refused() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let another = json!({"type": "LAUNCH", "appId": "233637DE"});
    let refused = remote.ask(PLATFORM, RECEIVER, another);
    assert_eq!(kind(&refused), "LAUNCH_ERROR");
    let app = remote.launch();
    let mut media = film().json(None);
    media["contentId"] = "".into();
    media["contentUrl"] = Value::Null;
    for load in [
        json!({"type": "LOAD", "media": media}),
        json!({"type": "LOAD"}),
    ] {
        let refused = remote.ask(&app, MEDIA, load);
        assert_eq!(kind(&refused), "INVALID_REQUEST");
        assert_eq!(refused["reason"], "INVALID_PARAMS", "of no URL");
    }
    assert_eq!(told(&kept), []);

    let id = remote.load(&app);
    let mut ask = |payload: Value| remote.ask(&app, MEDIA, payload);
    let another = ask(json!({"type": "PLAY", "mediaSessionId": id + 1}));
    assert_eq!(another["reason"], "INVALID_MEDIA_SESSION_ID");
    let none = ask(json!({"type": "PLAY"}));
    assert_eq!(none["reason"], "INVALID_MEDIA_SESSION_ID");
    let unknown = ask(json!({"type": "DANCE", "mediaSessionId": id}));
    assert_eq!(unknown["reason"], "INVALID_COMMAND");
    let nowhere = ask(json!({"type": "SEEK", "mediaSessionId": id}));
    assert_eq!(nowhere["reason"], "INVALID_PARAMS");
    assert_eq!(told(&kept).len(), 1, "the film");

    kept.core().owner.refuses = true;
    let refused = ask(json!({"type": "PAUSE", "mediaSessionId": id}));
    assert_eq!(kind(&refused), "INVALID_PLAYER_STATE");
    let refused = ask(json!({"type": "LOAD", "media": film().json(None)}));
    assert_eq!(kind(&refused), "LOAD_FAILED");
    let status = ask(json!({"type": "GET_STATUS"}));
    assert_eq!(
        status["status"][0]["mediaSessionId"], id,
        "what it had stays"
    );
}

/// An item for the queue: `name`, from the start.
fn item(name: &str) -> Value {
    json!({"media": {"contentId": format!("http://192.0.2.1/{name}"), "contentType": "audio/mpeg"}})
}

/// The names in the queue of `status`, what's loaded first.
fn queued(status: &Value) -> Vec<String> {
    let items = status["status"][0]["items"].as_array().unwrap();
    let url = |item: &Value| item["media"]["contentId"].as_str().unwrap().to_owned();
    (items.iter())
        .map(|item| url(item).rsplit('/').next().unwrap().to_owned())
        .collect()
}

/// What senders queue is played in its order as it goes on, each loaded by
/// its owner, and what's taken out isn't; and a load is in place of it all.
#[test]
fn it_goes_on_to_what_is_queued() {
    let (receiver, kept) = start();
    assert!(!kept.core().go_on(), "nothing loaded");
    let mut remote = Remote::connect(&receiver);
    let app = remote.launch();
    let id = remote.load(&app);
    assert!(!kept.core().go_on(), "nothing queued");
    let mut ask = |payload: Value| remote.ask(&app, MEDIA, payload);
    let insert = |items: Value, before: Value| json!({"type": "QUEUE_INSERT", "mediaSessionId": id, "items": items, "insertBefore": before});
    let mut last = item("last");
    last["startTime"] = 4.5.into();
    last["autoplay"] = false.into();
    last["activeTrackIds"] = json!([2]);
    let status = ask(insert(json!([item("a"), last]), Value::Null));
    assert_eq!(queued(&status), ["master.m3u8", "a", "last"]);
    let ids: Vec<&Value> = (status["status"][0]["items"].as_array().unwrap().iter())
        .map(|item| &item["itemId"])
        .collect();
    assert_eq!(*ids[0], status["status"][0]["currentItemId"]);
    let status = ask(insert(json!([item("b"), item("c")]), ids[2].clone()));
    assert_eq!(queued(&status), ["master.m3u8", "a", "b", "c", "last"]);
    let b = &status["status"][0]["items"][2]["itemId"];
    let remove = json!({"type": "QUEUE_REMOVE", "mediaSessionId": id, "itemIds": [b, ids[1]]});
    let status = ask(remove);
    assert_eq!(queued(&status), ["master.m3u8", "c", "last"]);
    told(&kept);

    // At the end of what's loaded, it says what it gets next.
    let next = &status["status"][0]["items"][1]["itemId"];
    kept.core().owner.playback.state = PlayerState::Idle(Some(IdleReason::Finished));
    let ended = ask(json!({"type": "GET_STATUS"}));
    assert_eq!(ended["status"][0]["playerState"], "IDLE");
    assert_eq!(ended["status"][0]["loadingItemId"], *next);
    assert!(kept.core().go_on());
    let on = ask(json!({"type": "GET_STATUS"}));
    assert_eq!(on["status"][0]["currentItemId"], *next);
    assert_eq!(on["status"][0]["mediaSessionId"], id);
    assert_eq!(queued(&on), ["c", "last"]);
    assert!(kept.core().go_on());
    let on = ask(json!({"type": "GET_STATUS"}));
    assert_eq!(on["status"][0]["activeTrackIds"], json!([2]));
    assert!(!kept.core().go_on(), "no more");
    let loaded: Vec<(String, f64, bool)> = (told(&kept).into_iter())
        .map(|told| match told {
            Told::Load(loaded) => (loaded.media.url, loaded.start, loaded.autoplay),
            told => panic!("{told:?}"),
        })
        .collect();
    assert_eq!(
        loaded,
        [
            ("http://192.0.2.1/c".into(), 0.0, true),
            ("http://192.0.2.1/last".into(), 4.5, false),
        ]
    );
    ask(insert(json!([item("a")]), Value::Null));
    let id = remote.load(&app);
    assert!(!kept.core().go_on(), "another is loaded");
    let mut ask = |payload: Value| remote.ask(&app, MEDIA, payload);
    ask(json!({"type": "QUEUE_INSERT", "mediaSessionId": id, "items": [item("a")]}));
    ask(json!({"type": "STOP", "mediaSessionId": id}));
    assert!(!kept.core().go_on(), "stopped");
    remote.load(&app);
    assert!(!kept.core().go_on(), "stopped, and another loaded");
}

/// What can't be queued is refused, and leaves the queue as it was; and
/// what its owner can't load isn't gone on to.
#[test]
fn what_cant_be_queued_is_refused() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let app = remote.launch();
    let id = remote.load(&app);
    let mut ask = |payload: Value| remote.ask(&app, MEDIA, payload);
    let mut numbered = item("a");
    numbered["itemId"] = 9.into();
    let unknown = json!(99);
    for (items, before) in [
        (Value::Null, &Value::Null),
        (json!([]), &Value::Null),
        (json!([item("a"), {"media": {}}]), &Value::Null),
        (json!([numbered]), &Value::Null),
        (json!([item("a")]), &unknown),
    ] {
        let asked = json!({
            "type": "QUEUE_INSERT",
            "mediaSessionId": id,
            "items": items,
            "insertBefore": before,
        });
        assert_eq!(ask(asked.clone())["reason"], "INVALID_PARAMS", "{asked}");
    }
    let remove = json!({"type": "QUEUE_REMOVE", "mediaSessionId": id});
    assert_eq!(ask(remove)["reason"], "INVALID_PARAMS");
    let status = ask(json!({"type": "GET_STATUS"}));
    assert_eq!(queued(&status), ["master.m3u8"]);

    let insert = json!({"type": "QUEUE_INSERT", "mediaSessionId": id, "items": [item("a")]});
    assert_eq!(queued(&ask(insert)), ["master.m3u8", "a"]);
    kept.core().owner.refuses = true;
    assert!(!kept.core().go_on());
    let status = ask(json!({"type": "GET_STATUS"}));
    assert_eq!(queued(&status), ["master.m3u8"], "what it had stays");
}

/// Stopped, or its app closed, it goes on to nothing.
#[test]
fn a_stopped_queue_is_gone() {
    let (receiver, kept) = start();
    let mut remote = Remote::connect(&receiver);
    let app = remote.launch();
    let insert =
        |id: u64| json!({"type": "QUEUE_INSERT", "mediaSessionId": id, "items": [item("a")]});
    let id = remote.load(&app);
    remote.ask(&app, MEDIA, insert(id));
    remote.ask(&app, MEDIA, json!({"type": "STOP", "mediaSessionId": id}));
    assert!(!kept.core().go_on());
    let id = remote.load(&app);
    let status = remote.ask(&app, MEDIA, insert(id));
    assert_eq!(queued(&status), ["master.m3u8", "a"]);
    kept.core().close_app(true);
    assert!(!kept.core().go_on());
}

/// A refused load is what the sender's session says.
#[test]
fn a_refused_load_is_a_session_s_error() {
    let (receiver, kept) = start();
    let mut session = Session::connect(&device(&receiver, "TV"), None).unwrap();
    kept.core().owner.refuses = true;
    assert!(matches!(
        session.load(&film(), &Load::default()),
        Err(Error::Refused { .. })
    ));
}

/// A message to what a sender isn't connected to isn't heard, nor is one
/// after it closes its connection there; what isn't there says so.
#[test]
fn only_what_a_sender_connected_to_hears_it() {
    let (receiver, _kept) = start();
    let mut first = Remote::connect(&receiver);
    let app = first.launch();
    let mut second = Remote::connect(&receiver);
    let status = json!({"type": "GET_STATUS", "requestId": 5});
    second.say(&app, MEDIA, &status);
    second.link("transport-9");
    let rest = second.rest();
    assert_eq!(rest.iter().map(kind).collect::<Vec<_>>(), ["CLOSE"]);
    second.link(&app);
    second.say(&app, MEDIA, &status);
    second.told("MEDIA_STATUS");
    second.say(&app, CONNECTION, &json!({"type": "CLOSE"}));
    second.say(&app, MEDIA, &status);
    assert_eq!(second.rest(), Vec::<Value>::new());
}

/// Senders are pinged as the heartbeat comes round, and one that answers
/// nothing for as long as a silence may last is let go of; one that
/// answers isn't.
#[test]
fn a_silent_sender_is_let_go_of_and_one_that_answers_is_kept() {
    let clock = Clock::stepped(Instant::now());
    let (receiver, kept) = start_by(clock.clone());
    let mut silent = Remote::connect(&receiver);
    let mut answering = Remote::connect(&receiver);
    let beats = SILENCE.as_secs() / HEARTBEAT_EVERY.as_secs();
    for _ in 1..beats {
        clock.until_waiting(2);
        clock.step(HEARTBEAT_EVERY);
        silent.told("PING");
        answering.told("PING");
        // Heard by the time it's answered itself.
        assert_eq!(answering.rest(), Vec::<Value>::new());
    }
    clock.until_waiting(2);
    clock.step(HEARTBEAT_EVERY);
    assert_eq!(silent.next(), None);
    answering.told("PING");
    until_gone(&kept, 1);
    answering.launch();
}

/// One address keeps as many connections as it may, though it says nothing
/// on them, and one more is closed.
#[test]
fn one_address_opens_no_more_connections_than_its_share() {
    let (receiver, _kept) = start();
    let connect = || TcpStream::connect(receiver.address()).unwrap();
    let open: Vec<_> = (0..LIMITS.from_one).map(|_| connect()).collect();
    let connections = receiver.listening.connections();
    connections.wait_for(LIMITS.from_one);
    assert_eq!(connect().read(&mut [0; 1]).unwrap_or(0), 0, "one too many");
    drop(open);
    connections.wait_for(0);
    Remote::connect(&receiver).launch();
}

/// Stopped, its senders are gone, and it takes no more.
#[test]
fn stopped_it_is_off_the_network() {
    let (receiver, kept) = start();
    let mut session = Session::connect(&device(&receiver, "TV"), None).unwrap();
    let address = receiver.address();
    drop(receiver);
    let ended = network::events::wait_for(&mut session, |event| matches!(event, Event::Ended(_)));
    assert!(ended.is_some());
    assert!(TcpStream::connect(address).is_err());
    drop(session);
    until_gone(&kept, 1);
}

/// It's found as what it says it is, by its certificate from then on.
#[test]
fn it_is_known_by_what_it_says_and_shows() {
    let (receiver, _kept) = start();
    let device = device(&receiver, "Living Room");
    assert_eq!(device.id, receiver.id());
    assert_eq!(device.name, "Living Room");
    assert_eq!(device.model, "Google TV Streamer");
    assert!(device.shows_video() && device.plays_audio() && !device.is_group());
    assert_eq!(device.showing, None);
    let known = receiver.config.certificate.fingerprint();
    assert!(Session::connect(&device, Some(known)).is_ok());
    let another = Certificate::new().unwrap().fingerprint();
    assert!(matches!(
        Session::connect(&device, Some(another)),
        Err(Error::CertificateChanged)
    ));
}
