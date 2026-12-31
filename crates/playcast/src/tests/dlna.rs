use std::cell::RefCell;
use std::future::poll_fn;
use std::iter;
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::time::Duration;

use dlna::receiver::SeekBy;
use dlna::{Device as Found, Error, Event, Kind as Of, Session as Sender, Volume};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use futures::executor::block_on;

use super::*;
use crate::device::Device;
use crate::kept::new_udn;
use crate::speaker::RATE;
use crate::speed::{Late, Speed};
use crate::testing::{Answer, Served, loaded, playback, stream};

/// It, open at loopback; what it shows, and what's told as that changes.
struct Rendering {
    dlna: Dlna,
    shown: Arc<Shown<Session>>,
    changed: UnboundedReceiver<()>,
}

/// Set to act as `device`.
fn settings(device: Device) -> Settings {
    Settings {
        device,
        name: "Den".into(),
        ..Settings::default()
    }
}

impl Rendering {
    /// Acting as `device`, by `clock`.
    fn start(device: Device, clock: Clock) -> Self {
        let (nudge, changed) = futures::channel::mpsc::unbounded();
        let shown = Shown::new(Session::default(), nudge);
        let dlna = Dlna::start(
            &settings(device),
            new_udn(),
            Ipv4Addr::LOCALHOST.into(),
            Arc::clone(&shown),
            Arc::new(Network::new(Speed::Unlimited)),
            RATE,
            clock,
        )
        .unwrap();
        Self {
            dlna,
            shown,
            changed,
        }
    }

    /// A TV, by the system's clock.
    fn tv() -> Self {
        Self::start(Device::DlnaTv, Clock::system())
    }

    /// It as a sender finds it.
    fn found(&self) -> Found {
        let location = format!("http://{}/description.xml", self.dlna.address());
        Found::describe(&location).unwrap()
    }

    /// A sender connected to it.
    fn sender(&self) -> Sender {
        Sender::connect(&self.found()).unwrap()
    }

    /// What it shows once `done` says so of it, as it changes.
    fn until(&mut self, done: impl Fn(&Session) -> bool) -> Session {
        loop {
            let session = self.shown.get();
            if done(&session) {
                return session;
            }
            block_on(self.changed.next()).expect("still shown");
        }
    }

    /// `sender` has it play what isn't at `served`, which says so only
    /// once the sender is told that it starts: where it failed before,
    /// that would never be said. Once it failed, what it shows.
    fn fails(&mut self, served: &Served, sender: &mut Sender) -> Session {
        served.holding(|| {
            sender.play().unwrap();
            told(sender, &TransportState::Transitioning);
        });
        self.until(|session| {
            let playback = session.playback.as_ref();
            playback.is_some_and(|playback| playback.failed.is_some())
        })
    }

    /// What it says it does.
    fn says(&self) -> receiver::Playback {
        self.dlna.kept.with(|core| core.owner.playback())
    }

    /// Has it do as it's `told`, as its receiver has.
    fn told(&self, told: Told) -> Result<(), Fault> {
        self.dlna.kept.with(|core| core.owner.told(told))
    }

    /// As its player tells it.
    fn goes_on(&self) {
        self.dlna.kept.with(|core| core.owner.go_on());
    }
}

/// A film at `url`, as it's cast.
fn film(url: &Url) -> dlna::Media {
    dlna::Media {
        url: url.to_string(),
        mime: "video/mp4".into(),
        features: None,
        kind: Of::Video,
        title: Some("Film".into()),
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        duration: None,
        size: None,
        subtitles: None,
    }
}

/// What `sender` is told next, waited for: it asks what it needs to.
fn hears(sender: &mut Sender) -> Option<Event> {
    block_on(poll_fn(|context| {
        loop {
            let heard = sender.poll_next_unpin(context);
            if heard.is_ready() || !sender.needs_poll() {
                return heard;
            }
            sender.poll();
        }
    }))
}

/// Waits till the sender is told it's in `state`.
fn told(sender: &mut Sender, state: &TransportState) {
    let mut heard = iter::from_fn(|| hears(sender));
    let is_so = |event: Event| matches!(event, Event::Status(status) if status.state == *state);
    assert!(heard.any(is_so), "ended before {state:?}");
}

/// The fault it's refused with.
fn refused<T: std::fmt::Debug>(asked: Result<T, Error>) -> Fault {
    match asked {
        Err(Error::Upnp { fault, .. }) => fault,
        other => panic!("not refused: {other:?}"),
    }
}

/// A sender finds the device picked, by its name and model, with all it
/// says it plays.
#[test]
fn a_sender_finds_the_device_picked() {
    for (device, plays) in [
        (Device::DlnaTv, DlnaDevice::Tv),
        (Device::DlnaBox, DlnaDevice::Box),
    ] {
        let rendering = Rendering::start(device, Clock::system());
        let found = rendering.found();
        assert_eq!(
            (found.id.as_str(), &*found.name),
            (rendering.dlna.udn(), "Den")
        );
        assert_eq!(found.model, device.model());
        assert_eq!(found.manufacturer, MANUFACTURER);
        let listed = dlna::Capability::parse_list(&plays.plays());
        assert_eq!(found.capabilities().unwrap(), listed, "{device:?}");
    }
}

/// Another kind of device isn't started as a renderer.
#[test]
fn another_device_is_no_renderer() {
    let (nudge, _) = futures::channel::mpsc::unbounded();
    let started = Dlna::start(
        &settings(Device::Plays),
        new_udn(),
        Ipv4Addr::LOCALHOST.into(),
        Shown::new(Session::default(), nudge),
        Arc::new(Network::new(Speed::Unlimited)),
        RATE,
        Clock::system(),
    );
    let err = started.err().expect("refused");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

/// What it's given plays once it's told to, from its start to its end:
/// its sender is told as it plays and as it stops there. Told to play
/// again, it plays from its start again.
#[test]
fn what_it_is_given_plays_once_told_to() {
    let served = stream(2);
    let clock = Clock::stepped(Instant::now());
    let mut rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let mut sender = rendering.sender();
    assert_eq!(sender.transport_state().unwrap(), TransportState::NoMedia);
    let media = dlna::Media {
        duration: Some(5.0),
        ..film(&served.url("video.m3u8"))
    };
    sender.load(&media).unwrap();
    assert_eq!(sender.transport_state().unwrap(), TransportState::Stopped);
    let at = sender.position().unwrap();
    assert_eq!(
        (at.position, at.duration),
        (Some(0.0), Some(5.0)),
        "as said"
    );
    assert_eq!(at.track_uri.as_deref(), Some(media.url.as_str()));
    assert_eq!(rendering.shown.get().playing(), None, "not told to yet");
    assert!(served.asked().is_empty());

    for time in ["first", "again"] {
        sender.play().unwrap();
        let shown = rendering.until(loaded);
        assert_eq!(shown.playing().unwrap().url, media.url, "{time}");
        assert_eq!(shown.rate, 1.0);
        told(&mut sender, &TransportState::Playing);
        clock.step(Duration::from_secs(1));
        let at = sender.position().unwrap();
        assert_eq!((at.position, at.duration), (Some(1.0), Some(4.0)), "{time}");
        clock.step(Duration::from_secs(3));
        told(&mut sender, &TransportState::Stopped);
        assert_eq!(sender.position().unwrap().position, Some(4.0), "{time}");
        assert!(!rendering.says().failed);
    }
}

/// How long a file lasts is as its sender said, till its decoder finds it.
#[test]
fn a_file_lasts_as_long_as_its_sender_said() {
    let served = Served::start();
    served.answer("film.mp4", Answer::media(1_000));
    let mut rendering = Rendering::tv();
    let mut sender = rendering.sender();
    let media = dlna::Media {
        duration: Some(12.0),
        ..film(&served.url("film.mp4"))
    };
    sender.load(&media).unwrap();
    sender.play().unwrap();
    let shown = rendering.until(|session| session.playback.is_some());
    assert_eq!(shown.playback.unwrap().duration, Some(12.0));
}

/// Pause, Play and Seek go to what plays; till it plays, and while it
/// waits for more, it's between states.
#[test]
fn pause_play_and_seek_go_to_what_plays() {
    let served = stream(3);
    let clock = Clock::stepped(Instant::now());
    let mut rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let mut sender = rendering.sender();
    sender.load(&film(&served.url("video.m3u8"))).unwrap();
    sender.play().unwrap();
    rendering.until(loaded);
    clock.step(Duration::from_secs(1));
    sender.pause().unwrap();
    told(&mut sender, &TransportState::Paused);
    let rated = |rate: f64| {
        move |session: &Session| {
            let playback = session.playback.as_ref();
            playback.is_some_and(|playback| playback.playhead.rate == rate)
        }
    };
    assert_eq!(rendering.until(rated(0.0)).rate, 0.0);
    clock.step(Duration::from_secs(1));
    assert_eq!(sender.position().unwrap().position, Some(1.0), "paused");

    sender.seek(4.0).unwrap();
    let position = rendering.shown.get().playing().unwrap().position;
    assert_eq!(position, Start::Seconds(4.0));
    rendering.until(|session| {
        let playback = session.playback.as_ref();
        playback.is_some_and(|playback| playback.playhead.position == 4.0)
    });
    assert_eq!(sender.position().unwrap().position, Some(4.0));
    assert_eq!(sender.transport_state().unwrap(), TransportState::Paused);

    sender.play().unwrap();
    let shown = rendering.until(|session| rated(1.0)(session) && loaded(session));
    assert_eq!((shown.rate, shown.players), (1.0, 2), "the same player");
    clock.step(Duration::from_secs(1));
    assert_eq!(sender.position().unwrap().position, Some(5.0));
    assert_eq!(sender.transport_state().unwrap(), TransportState::Playing);
}

/// With nothing given to it, what's asked of what plays is refused, and
/// so is a seek or a pause of what's stopped: before it's told to play,
/// and at its end.
#[test]
fn what_is_asked_of_what_does_not_play_is_refused() {
    let served = stream(1);
    let clock = Clock::stepped(Instant::now());
    let mut rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let mut sender = rendering.sender();
    let not_now = Fault::TransitionNotAvailable;
    assert_eq!(refused(sender.play()), not_now);
    assert_eq!(refused(sender.pause()), not_now);
    assert_eq!(refused(sender.seek(1.0)), not_now);
    assert_eq!(rendering.told(Told::Stop), Err(not_now));

    sender.load(&film(&served.url("video.m3u8"))).unwrap();
    assert_eq!(refused(sender.pause()), not_now);
    assert_eq!(refused(sender.seek(1.0)), not_now);

    sender.play().unwrap();
    rendering.until(loaded);
    clock.step(Duration::from_secs(2));
    told(&mut sender, &TransportState::Stopped);
    assert_eq!(refused(sender.seek(1.0)), not_now);
    assert_eq!(refused(sender.pause()), not_now);
}

/// What it's given while something plays takes its place, and waits to be
/// told to play. Given nothing, it has nothing; given what isn't fetched
/// over HTTP, it refuses it, and what plays plays on.
#[test]
fn what_it_is_given_takes_the_place_of_what_plays() {
    let served = stream(2);
    let url = served.url("video.m3u8");
    let mut rendering = Rendering::tv();
    let mut sender = rendering.sender();
    sender.load(&film(&url)).unwrap();
    sender.play().unwrap();
    rendering.until(loaded);

    let set = |url: &str| Told::Set {
        url: url.into(),
        metadata: String::new(),
    };
    for refused in [
        "rtsp://192.0.2.1/live",
        "ftp://192.0.2.1/film.mkv",
        "film.mkv",
    ] {
        assert_eq!(rendering.told(set(refused)), Err(Fault::ResourceNotFound));
    }
    assert!(rendering.shown.get().playing().is_some(), "plays on");

    let next = served.url("next.m3u8");
    sender.load(&film(&next)).unwrap();
    let shown = rendering.shown.get();
    assert_eq!((shown.playing(), &shown.playback), (None, &None));
    let says = rendering.says();
    assert_eq!((says.url.as_str(), says.position), (next.as_str(), 0.0));
    assert_eq!(says.state, TransportState::Stopped);

    rendering.told(set("")).unwrap();
    let says = rendering.says();
    assert_eq!(
        (says.url.as_str(), says.state),
        ("", TransportState::NoMedia)
    );
}

/// What it can't fetch stops with an error, which stays shown; told to
/// play it again, it tries again.
#[test]
fn what_is_not_there_stops_with_an_error() {
    let served = Served::start();
    served.answer("video.m3u8", Answer::status(404));
    let mut rendering = Rendering::tv();
    let mut sender = rendering.sender();
    sender.load(&film(&served.url("video.m3u8"))).unwrap();
    for players in [2, 3] {
        let shown = rendering.fails(&served, &mut sender);
        assert_eq!(shown.players, players);
        told(&mut sender, &TransportState::Stopped);
        let says = rendering.says();
        assert_eq!((says.state, says.failed), (TransportState::Stopped, true));
    }
}

/// What its sender says of what it casts is shown once it plays, and so
/// is the volume set, before it or as it plays, which its sender hears.
#[test]
fn what_its_sender_says_of_the_media_is_shown() {
    let served = stream(1);
    let rendering = Rendering::tv();
    let mut sender = rendering.sender();
    assert_eq!(sender.volume().unwrap().level, VOLUME as f32 / 100.0);
    sender.set_volume(0.25).unwrap();
    let cover = served.url("cover.jpg").to_string();
    let subtitles = served.url("film.srt").to_string();
    let media = dlna::Media {
        kind: Of::Audio,
        artist: Some("Band".into()),
        album: Some("Album".into()),
        cover: Some(dlna::Picture {
            url: cover.clone(),
            png: false,
            size: None,
        }),
        subtitles: Some(dlna::Subtitles {
            url: subtitles.clone(),
            mime: "text/srt".into(),
        }),
        ..film(&served.url("video.m3u8"))
    };
    sender.load(&media).unwrap();
    sender.play().unwrap();
    let mut given = Given {
        kind: None,
        title: Some("Film".into()),
        artist: Some("Band".into()),
        album: Some("Album".into()),
        cover: Some(cover),
        subtitles: Some(subtitles),
        volume: 25,
        muted: false,
        stream: None,
    };
    assert_eq!(rendering.shown.get().given, Some(given.clone()));
    sender.set_volume(0.75).unwrap();
    sender.set_muted(true).unwrap();
    (given.volume, given.muted) = (75, true);
    assert_eq!(rendering.shown.get().given, Some(given));
    let heard = Volume {
        level: 0.75,
        muted: true,
    };
    assert_eq!(sender.volume().unwrap(), heard);
}

/// A sender subscribed is shown by its address, with its subscriptions,
/// till it goes; what it cast plays on without it.
#[test]
fn a_sender_is_shown_while_it_is_subscribed() {
    let served = stream(2);
    let mut rendering = Rendering::tv();
    let mut sender = rendering.sender();
    let shown = rendering.until(|session| session.connections == 2);
    assert_eq!(shown.sender.as_deref(), Some("127.0.0.1"));
    sender.load(&film(&served.url("video.m3u8"))).unwrap();
    sender.play().unwrap();
    drop(sender);
    let shown = rendering.until(|session| session.connections == 0);
    assert_eq!(shown.sender, None);
    assert_eq!((shown.playing().is_some(), shown.rate), (true, 1.0));
}

/// Of two senders subscribed, the last to come is shown; once it's gone,
/// the other.
#[test]
fn the_last_sender_to_come_is_shown() {
    let rendering = Rendering::tv();
    let heard = |heard| rendering.dlna.kept.with(|core| core.owner.heard(heard));
    let subscribed = |sid: &str, at: [u8; 4]| Heard::Subscribed {
        sid: sid.into(),
        service: String::new(),
        callback: String::new(),
        at: at.into(),
    };
    let shown = || {
        let session = rendering.shown.get();
        (session.connections, session.sender)
    };
    heard(subscribed("uuid:1", [192, 0, 2, 1]));
    heard(subscribed("uuid:2", [192, 0, 2, 2]));
    assert_eq!(shown(), (2, Some("192.0.2.2".into())));
    heard(Heard::Gone {
        sid: "uuid:2".into(),
        unsubscribed: false,
    });
    assert_eq!(shown(), (1, Some("192.0.2.1".into())));
}

/// Stopped by its sender, nothing plays, though it still has what it was
/// given; let go of, it has nothing, and takes no more.
#[test]
fn stopped_nothing_plays() {
    let served = stream(2);
    let rendering = Rendering::tv();
    let mut sender = rendering.sender();
    let media = film(&served.url("video.m3u8"));
    sender.load(&media).unwrap();
    sender.play().unwrap();
    sender.stop();
    let shown = rendering.shown.get();
    assert_eq!((shown.playing(), &shown.given), (None, &None));
    let says = rendering.says();
    assert_eq!(
        (says.url, says.state),
        (media.url.clone(), TransportState::Stopped)
    );

    let mut sender = rendering.sender();
    sender.play().unwrap();
    rendering.dlna.kept.with(|core| core.owner.stop());
    assert_eq!(rendering.shown.get().playing(), None);
    assert_eq!(rendering.says().state, TransportState::NoMedia);
    let not_now = Fault::TransitionNotAvailable;
    assert_eq!(refused(sender.load(&media)), not_now);
}

/// Dropped, it takes no more senders, and has nothing left of what one gave
/// it.
#[test]
fn dropped_it_takes_no_more_senders() {
    let rendering = Rendering::tv();
    let found = rendering.found();
    let url = Url::parse("http://127.0.0.1:9/video.mp4").unwrap();
    rendering.sender().load(&film(&url)).unwrap();
    let kept = Arc::clone(&rendering.dlna.kept);
    let state = || kept.with(|core| core.owner.playback().state);
    assert_eq!(state(), TransportState::Stopped);
    drop(rendering);
    assert!(found.capabilities().is_err());
    assert_eq!(state(), TransportState::NoMedia);
}

/// An announcement a test reads: what was announced, and gone.
struct Recorded(Rc<RefCell<Vec<String>>>);

impl Drop for Recorded {
    fn drop(&mut self) {
        self.0.borrow_mut().push("gone".into());
    }
}

/// It's announced by the name given; by another, it's gone, then
/// announced again, as senders look at who it is as it comes; dropped,
/// it's gone. One that can't be announced says why, and isn't.
#[test]
fn it_is_announced_again_by_another_name() {
    let mut rendering = Rendering::tv();
    let notes = Rc::new(RefCell::new(Vec::new()));
    for name in ["Kitchen", "Loft"] {
        let recorded = Rc::clone(&notes);
        rendering
            .dlna
            .announce_with(name, |receiver| {
                let location = format!("http://{}/description.xml", receiver.address());
                let found = Found::describe(&location).unwrap();
                recorded.borrow_mut().push(found.name);
                Ok(Box::new(Recorded(Rc::clone(&recorded))))
            })
            .unwrap();
    }
    assert_eq!(*notes.borrow(), ["Kitchen", "gone", "Loft"]);
    let failed = rendering
        .dlna
        .announce_with("Hall", |_| Err(io::ErrorKind::NetworkDown.into()));
    assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::NetworkDown);
    assert_eq!(*notes.borrow(), ["Kitchen", "gone", "Loft", "gone"]);
    assert_eq!(rendering.found().name, "Hall");
}

/// Set to answer late, an answer waits as late as is picked for it, by its
/// clock; set to answer at once, it doesn't wait.
#[test]
fn set_to_answer_late_each_answer_waits_as_late_as_is_picked() {
    let clock = Clock::stepped(Instant::now());
    let rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let kept = Arc::clone(&rendering.dlna.kept);
    let answering = Answering::Subscription { renewed: false };
    // The receiver's own thread, which waits for events to send.
    clock.until_waiting(1);
    // At once, with the clock never stepped.
    kept.deliver(answering);
    let late = Late::at(0.5);
    kept.with(|core| {
        core.owner.random = fastrand::Rng::with_seed(7);
        core.owner.network.set_late(late);
    });
    let picked = late.pick(&mut fastrand::Rng::with_seed(7));
    assert!(picked > Duration::from_millis(1), "{picked:?}");
    let answered = std::thread::spawn(move || kept.deliver(answering));
    clock.until_waiting(2);
    clock.step(picked - Duration::from_millis(1));
    assert_eq!(clock.waiting(), 2, "not yet");
    clock.step(Duration::from_millis(1));
    answered.join().unwrap();
}

/// What it does is said as a TV says it.
#[test]
fn what_plays_is_said_as_a_tv_says_it() {
    let now = Instant::now();
    let mut cast = Cast {
        volume: 30,
        muted: true,
        ..Cast::default()
    };
    let mut session = Session::default();
    let nothing = said(&cast, &session, now);
    assert_eq!(nothing.state, TransportState::NoMedia);
    assert_eq!((nothing.volume, nothing.muted), (30, true));
    let url = Url::parse("http://192.0.2.1/film.mp4").unwrap();
    let film = super::Media {
        said: url.to_string(),
        url,
        metadata: "<DIDL-Lite/>".into(),
        described: Described {
            duration: Some(12.0),
            ..Described::default()
        },
    };
    cast.given = Some(film.clone());
    let says = |session: &Session, now| {
        let says = said(&cast, session, now);
        assert_eq!((says.volume, says.muted), (30, true));
        assert_eq!(says.metadata, "<DIDL-Lite/>");
        assert_eq!(says.track, None);
        (says.state, says.failed, says.position, says.duration)
    };
    let stopped = TransportState::Stopped;
    assert_eq!(says(&session, now), (stopped.clone(), false, 0.0, 12.0));

    session.queue = vec![Item {
        uuid: None,
        url: "http://192.0.2.1/film.mp4".into(),
        position: Start::Seconds(3.0),
    }];
    session.rate = 1.0;
    let between = TransportState::Transitioning;
    assert_eq!(says(&session, now), (between.clone(), false, 3.0, 12.0));
    session.rate = 0.0;
    let paused = TransportState::Paused;
    assert_eq!(says(&session, now), (paused.clone(), false, 3.0, 12.0));

    session.rate = 1.0;
    session.playback = Some(playback(10.0, 3.0, 1.0, now));
    let later = now + Duration::from_secs(2);
    let playing = TransportState::Playing;
    assert_eq!(says(&session, later), (playing, false, 5.0, 10.0));
    session.playback.as_mut().unwrap().playhead.waiting = true;
    assert_eq!(says(&session, later), (between, false, 3.0, 10.0));
    session.rate = 0.0;
    assert_eq!(says(&session, later), (paused, false, 3.0, 10.0));

    session.playback = Some(playback(10.0, 10.0, 0.0, now));
    assert_eq!(says(&session, now), (stopped.clone(), false, 10.0, 10.0));
    let mut failed = playback(10.0, 4.0, 1.0, now);
    failed.failed = Some(loader::Failed {
        name: "film.mp4".into(),
        error: crate::fetch::Error::Status(404),
    });
    session.playback = Some(failed.clone());
    session.rate = 1.0;
    assert_eq!(says(&session, now), (stopped.clone(), true, 4.0, 10.0));

    // With more to come, it's between the two at its end, but not where it
    // failed.
    cast.next = Some(film);
    session.playback = Some(playback(10.0, 10.0, 1.0, now));
    let at_end = said(&cast, &session, now);
    assert_eq!(at_end.state, TransportState::Transitioning);
    assert_eq!(at_end.next_url, "http://192.0.2.1/film.mp4");
    assert_eq!(at_end.next_metadata, "<DIDL-Lite/>");
    // Nor where that came once it had ended.
    cast.stage = Stage::Ended;
    assert_eq!(said(&cast, &session, now).state, stopped);
    cast.stage = Stage::On;
    session.playback = Some(failed);
    assert_eq!(said(&cast, &session, now).state, stopped);
}

/// What it's given to play next plays from its start once what plays
/// ends, its sender told of no stop between them; at the end of that, it
/// stops.
#[test]
fn it_goes_on_to_what_is_next() {
    let (first, second) = (stream(1), stream(2));
    let clock = Clock::stepped(Instant::now());
    let mut rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let mut sender = rendering.sender();
    sender.load(&film(&first.url("video.m3u8"))).unwrap();
    sender.play().unwrap();
    rendering.until(loaded);
    told(&mut sender, &TransportState::Playing);
    let next = dlna::Media {
        title: Some("Next".into()),
        ..film(&second.url("video.m3u8"))
    };
    sender.set_next(Some(&next)).unwrap();
    assert_eq!(rendering.says().next_url, next.url);
    assert!(second.asked().is_empty(), "not yet");

    clock.step(Duration::from_secs(2));
    let shown = rendering.until(|session| {
        loaded(session) && session.playing().is_some_and(|item| item.url == next.url)
    });
    assert_eq!(shown.given.unwrap().title.as_deref(), Some("Next"));
    let goes_on = iter::from_fn(|| hears(&mut sender)).any(|event| match event {
        Event::Status(status) => {
            assert_ne!(status.state, TransportState::Stopped, "between them");
            let on = status.url.as_ref() == Some(&next.url);
            on && status.state == TransportState::Playing
        }
        _ => false,
    });
    assert!(goes_on);
    let says = rendering.says();
    assert_eq!((says.url.as_str(), says.position), (&*next.url, 0.0));
    assert_eq!(says.next_url, "", "once");
    clock.step(Duration::from_secs(1));
    assert_eq!(sender.position().unwrap().position, Some(1.0));
    clock.step(Duration::from_secs(3));
    told(&mut sender, &TransportState::Stopped);
}

/// It stops at the end of what plays where what was next was taken back,
/// or went as it was given something else; and where what plays fails.
/// What isn't fetched over HTTP isn't taken as next.
#[test]
fn it_goes_on_to_nothing_it_is_not_to() {
    let (first, second) = (stream(1), stream(1));
    let clock = Clock::stepped(Instant::now());
    let mut rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let mut sender = rendering.sender();
    let (now, next) = (
        film(&first.url("video.m3u8")),
        film(&second.url("video.m3u8")),
    );
    for how in ["taken back", "given another"] {
        sender.load(&now).unwrap();
        sender.set_next(Some(&next)).unwrap();
        match how {
            "taken back" => sender.set_next(None).unwrap(),
            _ => sender.load(&now).unwrap(),
        }
        assert_eq!(rendering.says().next_url, "", "{how}");
        sender.play().unwrap();
        rendering.until(loaded);
        told(&mut sender, &TransportState::Playing);
        clock.step(Duration::from_secs(2));
        told(&mut sender, &TransportState::Stopped);
        assert_eq!(rendering.says().url, now.url, "{how}");
    }

    // As its player tells it, which may be yet to.
    rendering.goes_on();
    sender.set_next(Some(&next)).unwrap();
    let ftp = Told::Next {
        url: "ftp://192.0.2.1/film.mkv".into(),
        metadata: String::new(),
    };
    assert_eq!(rendering.told(ftp), Err(Fault::ResourceNotFound));
    assert_eq!(rendering.says().next_url, next.url, "the one before stays");

    sender.load(&film(&first.url("none.m3u8"))).unwrap();
    sender.set_next(Some(&next)).unwrap();
    rendering.fails(&first, &mut sender);
    told(&mut sender, &TransportState::Stopped);
    let says = rendering.says();
    assert!(says.failed && says.next_url == next.url, "{says:?}");
    assert!(second.asked().is_empty());
}

/// Given what's next only once it ended, it stays stopped there. Played
/// again, it goes on to that at the end.
#[test]
fn what_is_next_once_it_ended_waits_till_it_is_played_again() {
    let (first, second) = (stream(1), stream(1));
    let clock = Clock::stepped(Instant::now());
    let mut rendering = Rendering::start(Device::DlnaTv, clock.clone());
    let mut sender = rendering.sender();
    let (now, next) = (
        film(&first.url("video.m3u8")),
        film(&second.url("video.m3u8")),
    );
    sender.load(&now).unwrap();
    sender.play().unwrap();
    rendering.until(loaded);
    clock.step(Duration::from_secs(2));
    // As its player tells it, which may be yet to.
    rendering.goes_on();
    sender.set_next(Some(&next)).unwrap();
    // As its player tells it again, where its network is set.
    rendering.goes_on();
    let says = rendering.says();
    assert_eq!((says.url, says.state), (now.url, TransportState::Stopped));
    assert_eq!(says.next_url, next.url);
    assert!(second.asked().is_empty(), "not till it's played again");

    sender.play().unwrap();
    rendering.until(loaded);
    clock.step(Duration::from_secs(2));
    rendering.until(|session| {
        loaded(session) && session.playing().is_some_and(|item| item.url == next.url)
    });
    assert_eq!(rendering.says().state, TransportState::Playing);
}

/// It goes by the time in the media whichever way a seek says it.
#[test]
fn a_seek_goes_by_the_media_s_time_either_way() {
    let served = stream(3);
    let mut rendering = Rendering::tv();
    let mut sender = rendering.sender();
    sender.load(&film(&served.url("video.m3u8"))).unwrap();
    sender.play().unwrap();
    rendering.until(loaded);
    for (by, to) in [(SeekBy::Track, 2.0), (SeekBy::Media, 3.0)] {
        rendering.told(Told::Seek { by, to }).unwrap();
        let position = rendering.shown.get().playing().unwrap().position;
        assert_eq!(position, Start::Seconds(to), "{by:?}");
    }
}
