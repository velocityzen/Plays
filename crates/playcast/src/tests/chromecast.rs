use std::cell::RefCell;
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::time::Duration;

use chromecast::{
    Device as Found, Ended, Error, Event, Image, Load, Record, Session as Sender, Song, StreamType,
};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use futures::executor::block_on;
use network::events::{Receiver as Events, wait_for};

use super::*;
use crate::device::Device;
use crate::speaker::RATE;
use crate::speed::{Late, Speed};
use crate::testing::{Answer, Served, loaded, playback, stream};

/// It, open at loopback; what it shows, and what's told as that changes.
struct Casting {
    chromecast: Chromecast,
    shown: Arc<Shown<Session>>,
    changed: UnboundedReceiver<()>,
}

/// It acting as `device`, by `clock`, or why it doesn't.
fn started(device: Device, clock: Clock) -> io::Result<Casting> {
    let (nudge, changed) = futures::channel::mpsc::unbounded();
    let shown = Shown::new(Session::default(), nudge);
    let settings = Settings {
        device,
        name: "Den".into(),
        ..Settings::default()
    };
    let chromecast = Chromecast::start(
        &settings,
        CastIdentity::new()?,
        Ipv4Addr::LOCALHOST.into(),
        Arc::clone(&shown),
        Arc::new(Network::new(Speed::Unlimited)),
        RATE,
        clock,
    )?;
    Ok(Casting {
        chromecast,
        shown,
        changed,
    })
}

impl Casting {
    /// A Google TV Streamer, by the system's clock.
    fn tv() -> Self {
        started(Device::GoogleTvStreamer, Clock::system()).unwrap()
    }

    /// It as a sender finds it, by the name it has.
    fn found(&self) -> Found {
        found(&self.chromecast.receiver.service("Den"))
    }

    /// A sender connected to it, and what it's told.
    fn sender(&self) -> (Sender, Events<Event>) {
        Sender::connect(&self.found(), None).unwrap()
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
}

/// The device a sender finds at loopback by `service`.
fn found(service: &Service) -> Found {
    let record = Record {
        instance: service.instance.clone(),
        addresses: vec![Ipv4Addr::LOCALHOST.into()],
        port: service.port,
        txt: service.txt.iter().cloned().collect(),
    };
    Found::from_record(&record).unwrap()
}

/// A film at `url`, as it's cast.
fn film(url: &Url) -> Media {
    Media {
        url: url.to_string(),
        content_type: "application/x-mpegURL".into(),
        stream_type: StreamType::Buffered,
        title: Some("Film".into()),
        song: None,
        cover: None,
        duration: None,
        text_tracks: Vec::new(),
        hls_segments: Some(HlsSegments::Fmp4),
    }
}

/// Waits till the sender is told it's in `state`: where it is then.
fn told(events: &mut Events<Event>, state: PlayerState) -> f64 {
    let heard = wait_for(
        events,
        |event| matches!(event, Event::Media(status) if status.state == state),
    );
    match heard {
        Some(Event::Media(status)) => status.position,
        other => panic!("ended before {state:?}: {other:?}"),
    }
}

/// Whether all of what plays is loaded, and its player plays at `rate`.
fn rated(rate: f64) -> impl Fn(&Session) -> bool {
    move |session| {
        let playback = session.playback.as_ref();
        loaded(session) && playback.is_some_and(|playback| playback.playhead.rate == rate)
    }
}

const FINISHED: PlayerState = PlayerState::Idle(Some(IdleReason::Finished));

/// A sender finds the device picked, by its name and model, as one that
/// shows pictures.
#[test]
fn a_sender_finds_the_device_picked() {
    for device in [
        Device::GoogleTvStreamer,
        Device::ChromecastHd,
        Device::Chromecast,
    ] {
        let casting = started(device, Clock::system()).unwrap();
        let found = casting.found();
        assert_eq!(found.id, casting.chromecast.id());
        assert_eq!((&*found.name, &*found.model), ("Den", device.model()));
        assert!(found.shows_video() && found.plays_audio(), "{device:?}");
        assert!(!found.is_group(), "{device:?}");
        let known = casting.chromecast.fingerprint();
        assert!(Sender::connect(&found, Some(known)).is_ok(), "{device:?}");
    }
}

/// Another kind of device isn't started as one.
#[test]
fn another_device_is_no_cast_device() {
    let err = started(Device::DlnaTv, Clock::system())
        .err()
        .expect("refused");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

/// What it's told to load plays from where it says to its end, its sender
/// told as it plays and as it ends there. Loaded again, it plays again.
#[test]
fn what_it_loads_plays_to_its_end() {
    let served = stream(2);
    let clock = Clock::stepped(Instant::now());
    let mut casting = started(Device::GoogleTvStreamer, clock.clone()).unwrap();
    let (sender, mut events) = casting.sender();
    assert_eq!(sender.status().unwrap(), None, "nothing loaded");
    let media = Media {
        duration: Some(5.0),
        ..film(&served.url("video.m3u8"))
    };
    for time in ["first", "again"] {
        let load = Load {
            start: 1.0,
            ..Load::default()
        };
        let status = sender.load(&media, &load).unwrap();
        assert_eq!(status.position, 1.0, "{time}");
        let shown = casting.until(loaded);
        assert_eq!(shown.playing().unwrap().url, media.url, "{time}");
        assert_eq!(shown.rate, 1.0);
        told(&mut events, PlayerState::Playing);
        clock.step(Duration::from_secs(1));
        let status = sender.status().unwrap().unwrap();
        assert_eq!((status.position, status.duration), (2.0, Some(4.0)));
        clock.step(Duration::from_secs(2));
        assert_eq!(told(&mut events, FINISHED), 4.0, "{time}");
        assert!(matches!(sender.play(), Err(Error::Refused { .. })), "over");
    }
}

/// What's queued plays from where it says once what plays ends, its sender
/// told of no end between them; at the end of that, it ends.
#[test]
fn it_goes_on_to_what_is_queued() {
    let (first, second) = (stream(1), stream(2));
    let clock = Clock::stepped(Instant::now());
    let mut casting = started(Device::GoogleTvStreamer, clock.clone()).unwrap();
    let (sender, mut events) = casting.sender();
    sender
        .load(&film(&first.url("video.m3u8")), &Load::default())
        .unwrap();
    casting.until(loaded);
    told(&mut events, PlayerState::Playing);
    let next = Media {
        title: Some("Next".into()),
        ..film(&second.url("video.m3u8"))
    };
    let from = Load {
        start: 1.0,
        ..Load::default()
    };
    sender.queue_next(&next, &from).unwrap();
    assert!(second.asked().is_empty(), "not yet");

    clock.step(Duration::from_secs(2));
    let shown = casting.until(|session| {
        loaded(session) && session.playing().is_some_and(|item| item.url == next.url)
    });
    assert_eq!(shown.given.unwrap().title.as_deref(), Some("Next"));
    let on = wait_for(&mut events, |event| match event {
        Event::Media(status) => {
            assert_ne!(status.state, FINISHED, "between them");
            let on = status.url.as_ref() == Some(&next.url);
            on && status.state == PlayerState::Playing
        }
        _ => false,
    });
    assert!(on.is_some());
    clock.step(Duration::from_secs(1));
    assert_eq!(sender.status().unwrap().unwrap().position, 2.0);
    // Each done before the time moves on: its player hears of it on a
    // thread of its own.
    sender.pause().unwrap();
    casting.until(rated(0.0));
    sender.play().unwrap();
    casting.until(rated(1.0));
    clock.step(Duration::from_secs(2));
    assert_eq!(told(&mut events, FINISHED), 4.0);
}

/// It ends with what plays where what was queued was taken back, or went
/// as it was given something else; and where what plays fails.
#[test]
fn it_goes_on_to_nothing_it_is_not_to() {
    let (first, second) = (stream(1), stream(1));
    let clock = Clock::stepped(Instant::now());
    let mut casting = started(Device::GoogleTvStreamer, clock.clone()).unwrap();
    let (sender, mut events) = casting.sender();
    let load = Load::default();
    let (now, next) = (
        film(&first.url("video.m3u8")),
        film(&second.url("video.m3u8")),
    );
    for how in ["taken back", "given another"] {
        sender.load(&now, &load).unwrap();
        sender.queue_next(&next, &load).unwrap();
        match how {
            "taken back" => sender.take_back_next().unwrap(),
            _ => drop(sender.load(&now, &load).unwrap()),
        }
        casting.until(loaded);
        told(&mut events, PlayerState::Playing);
        clock.step(Duration::from_secs(2));
        assert_eq!(told(&mut events, FINISHED), 2.0, "{how}");
        assert_eq!(casting.shown.get().playing().unwrap().url, now.url);
    }

    sender.load(&film(&first.url("none.m3u8")), &load).unwrap();
    // Refused where it failed by then.
    let _ = sender.queue_next(&next, &load);
    told(&mut events, PlayerState::Idle(Some(IdleReason::Error)));
    assert!(second.asked().is_empty());
}

/// How long a file lasts is as its sender said, till its decoder finds it.
#[test]
fn a_file_lasts_as_long_as_its_sender_said() {
    let served = Served::start();
    served.answer("film.mp4", Answer::media(1_000));
    let mut casting = Casting::tv();
    let (sender, _events) = casting.sender();
    let media = Media {
        duration: Some(12.0),
        ..film(&served.url("film.mp4"))
    };
    let status = sender.load(&media, &Load::default()).unwrap();
    assert_eq!(status.duration, Some(12.0));
    let shown = casting.until(|session| session.playback.is_some());
    assert_eq!(shown.playback.unwrap().duration, Some(12.0));
}

/// Loaded to wait, it waits paused; Play, Pause and Seek go to what plays.
#[test]
fn pause_play_and_seek_go_to_what_plays() {
    let served = stream(3);
    let clock = Clock::stepped(Instant::now());
    let mut casting = started(Device::GoogleTvStreamer, clock.clone()).unwrap();
    let (sender, _events) = casting.sender();
    let load = Load {
        autoplay: false,
        ..Load::default()
    };
    let status = sender.load(&film(&served.url("video.m3u8")), &load);
    assert_eq!(status.unwrap().state, PlayerState::Paused);
    assert_eq!(casting.until(loaded).rate, 0.0);
    clock.step(Duration::from_secs(1));
    let status = sender.status().unwrap().unwrap();
    assert_eq!((status.state, status.position), (PlayerState::Paused, 0.0));

    sender.play().unwrap();
    let shown = casting.until(rated(1.0));
    assert_eq!((shown.rate, shown.players), (1.0, 1), "the same player");
    clock.step(Duration::from_secs(1));
    let status = sender.status().unwrap().unwrap();
    assert_eq!((status.state, status.position), (PlayerState::Playing, 1.0));

    sender.pause().unwrap();
    assert_eq!(casting.until(rated(0.0)).rate, 0.0);
    sender.seek(4.0).unwrap();
    let position = casting.shown.get().playing().unwrap().position;
    assert_eq!(position, Start::Seconds(4.0));
    casting.until(|session| {
        let playback = session.playback.as_ref();
        playback.is_some_and(|playback| playback.playhead.position == 4.0)
    });
    let status = sender.status().unwrap().unwrap();
    assert_eq!((status.state, status.position), (PlayerState::Paused, 4.0));
}

/// What isn't fetched over HTTP isn't loaded, and what plays plays on.
#[test]
fn what_is_not_fetched_over_http_is_not_loaded() {
    let served = stream(2);
    let mut casting = Casting::tv();
    let (sender, _events) = casting.sender();
    let media = film(&served.url("video.m3u8"));
    sender.load(&media, &Load::default()).unwrap();
    casting.until(loaded);
    for refused in ["rtsp://192.0.2.1/live", "ftp://192.0.2.1/a.mkv", "a.mkv"] {
        let other = Media {
            url: refused.into(),
            ..media.clone()
        };
        let answered = sender.load(&other, &Load::default());
        assert!(matches!(answered, Err(Error::Refused { .. })), "{refused}");
    }
    let shown = casting.shown.get();
    assert_eq!(shown.playing().unwrap().url, media.url, "plays on");
    assert!(sender.pause().is_ok());
}

/// What it can't fetch goes idle for an error, which stays shown.
#[test]
fn what_is_not_there_goes_idle_with_an_error() {
    let served = Served::start();
    served.answer("video.m3u8", Answer::status(404));
    let mut casting = Casting::tv();
    let (sender, mut events) = casting.sender();
    let media = film(&served.url("video.m3u8"));
    sender.load(&media, &Load::default()).unwrap();
    told(&mut events, PlayerState::Idle(Some(IdleReason::Error)));
    let shown = casting.until(|session| session.playback.is_some());
    assert!(shown.playback.unwrap().failed.is_some());
    assert!(sender.pause().is_err());
}

/// What its sender says of what it loads is shown, its subtitles with
/// whether they're on, and so are its volume and the stream's.
#[test]
fn what_its_sender_says_of_the_media_is_shown() {
    let served = stream(1);
    let casting = Casting::tv();
    let (sender, _events) = casting.sender();
    sender.set_volume(0.25).unwrap();
    let track = TextTrack {
        id: 1,
        url: "http://192.0.2.1/film.vtt".into(),
        content_type: "text/vtt".into(),
        name: "English".into(),
        language: Some("en".into()),
    };
    let song = Media {
        song: Some(Song {
            artist: Some("Band".into()),
            album: Some("Album".into()),
            album_artist: None,
        }),
        cover: Some(Image {
            url: "http://192.0.2.1/cover.jpg".into(),
            size: None,
        }),
        text_tracks: vec![track.clone()],
        ..film(&served.url("video.m3u8"))
    };
    let load = Load {
        active_tracks: vec![1],
        ..Load::default()
    };
    sender.load(&song, &load).unwrap();
    let mut given = Given {
        kind: Some("application/x-mpegURL, fMP4".into()),
        title: Some("Film".into()),
        artist: Some("Band".into()),
        album: Some("Album".into()),
        cover: Some("http://192.0.2.1/cover.jpg".into()),
        subtitles: Some(track.url.clone()),
        volume: 25,
        muted: false,
        stream: Some((100, false)),
    };
    assert_eq!(casting.shown.get().given, Some(given.clone()));

    sender.set_tracks(&[], None).unwrap();
    sender.set_stream_volume(0.6, true).unwrap();
    sender.set_muted(true).unwrap();
    given.subtitles = Some("http://192.0.2.1/film.vtt, off".into());
    given.stream = Some((60, true));
    given.muted = true;
    assert_eq!(casting.shown.get().given, Some(given));
    let volume = sender.volume().unwrap();
    assert_eq!((volume.level, volume.muted), (0.25, true));
}

/// Senders are shown while they're connected, the last to come by its
/// address; what one cast plays on without it.
#[test]
fn a_sender_is_shown_while_it_is_connected() {
    let served = stream(2);
    let mut casting = Casting::tv();
    let (sender, _events) = casting.sender();
    let (another, _others) = casting.sender();
    let shown = casting.until(|session| session.connections == 2);
    assert_eq!(shown.sender.as_deref(), Some("127.0.0.1"));
    drop(another);
    casting.until(|session| session.connections == 1);
    let media = film(&served.url("video.m3u8"));
    sender.load(&media, &Load::default()).unwrap();
    drop(sender);
    let shown = casting.until(|session| session.connections == 0);
    assert_eq!(shown.sender, None);
    assert_eq!((shown.playing().is_some(), shown.rate), (true, 1.0));
}

/// Of two senders, the last to come is shown; once it's gone, the other.
#[test]
fn the_last_sender_to_come_is_shown() {
    let casting = Casting::tv();
    let owned = Owned(Arc::clone(&casting.chromecast.owner));
    let shown = || {
        let session = casting.shown.get();
        (session.connections, session.sender)
    };
    for id in [1, 2] {
        let at = IpAddr::from([192, 0, 2, id as u8]);
        owned.heard(Heard::Connected { id, at });
    }
    assert_eq!(shown(), (2, Some("192.0.2.2".into())));
    owned.heard(Heard::Gone { id: 2 });
    assert_eq!(shown(), (1, Some("192.0.2.1".into())));
}

/// Its app closed by its sender, nothing plays; let go of, its senders
/// are gone, and nothing more is loaded.
#[test]
fn stopped_nothing_plays() {
    let served = stream(2);
    let casting = Casting::tv();
    let (sender, _events) = casting.sender();
    let media = film(&served.url("video.m3u8"));
    sender.load(&media, &Load::default()).unwrap();
    sender.stop();
    let shown = casting.shown.get();
    assert_eq!((shown.playing(), &shown.given), (None, &None));

    let (sender, mut events) = casting.sender();
    assert_eq!(sender.status().unwrap(), None);
    casting.chromecast.owner.stop();
    assert!(sender.load(&media, &Load::default()).is_err());
    let found = casting.found();
    drop(casting);
    let ended = wait_for(&mut events, |event| matches!(event, Event::Ended(_)));
    assert_eq!(ended, Some(Event::Ended(Ended::Gone)));
    assert!(Sender::connect(&found, None).is_err());
}

/// Let go of as it plays, with its sender still there, it shows and plays
/// nothing more.
#[test]
fn let_go_of_as_it_plays_it_plays_nothing() {
    let served = stream(2);
    let casting = Casting::tv();
    let (sender, _events) = casting.sender();
    let media = film(&served.url("video.m3u8"));
    sender.load(&media, &Load::default()).unwrap();
    let Casting {
        chromecast, shown, ..
    } = casting;
    assert!(shown.get().playing().is_some());
    drop(chromecast);
    let shown = shown.get();
    assert_eq!((shown.playing(), &shown.given), (None, &None));
}

/// An advert a test reads: who it was, and gone.
struct Recorded(Rc<RefCell<Vec<String>>>);

impl Advertised for Recorded {
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError> {
        panic!("its instance stays: {instance}");
    }

    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError> {
        let name = txt.iter().find(|(key, _)| *key == "fn");
        self.0.borrow_mut().push(name.unwrap().1.into());
        Ok(())
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        self.0.borrow_mut().push("gone".into());
    }
}

/// It's advertised by the name given, by a host of its own; by another,
/// its record says so; dropped, it's gone. One that can't be advertised
/// says why.
#[test]
fn it_is_advertised_by_the_name_given() {
    let mut casting = Casting::tv();
    let failed = casting
        .chromecast
        .announce_with("Den", |_, _| Err(AdvertError::Txt("no".into())));
    assert!(failed.is_err());
    let notes = Rc::new(RefCell::new(Vec::new()));
    let id = casting.chromecast.id().to_owned();
    for name in ["Kitchen", "Loft"] {
        let recorded = Rc::clone(&notes);
        casting
            .chromecast
            .announce_with(name, |host, service| {
                assert_eq!(host, format!("playcast-{}.local.", &id[..8]));
                recorded.borrow_mut().push(found(&service).name);
                Ok(Box::new(Recorded(recorded.clone())))
            })
            .unwrap();
    }
    assert_eq!(*notes.borrow(), ["Kitchen", "Loft"]);
    drop(casting);
    assert_eq!(*notes.borrow(), ["Kitchen", "Loft", "gone"]);
}

/// Set to answer late, an answer waits as late as is picked for it, by its
/// clock; set to answer at once, it doesn't wait.
#[test]
fn set_to_answer_late_each_answer_waits_as_late_as_is_picked() {
    let clock = Clock::stepped(Instant::now());
    let casting = started(Device::Chromecast, clock.clone()).unwrap();
    let owner = Arc::clone(&casting.chromecast.owner);
    // The receiver's own thread, which waits for what to tell.
    clock.until_waiting(1);
    // At once, with the clock never stepped.
    Owned(Arc::clone(&owner)).deliver();
    *lock(&owner.random) = fastrand::Rng::with_seed(7);
    let late = Late::at(0.5);
    owner.network.set_late(late);
    let picked = late.pick(&mut fastrand::Rng::with_seed(7));
    assert!(picked > Duration::from_millis(1), "{picked:?}");
    let answered = std::thread::spawn(move || Owned(owner).deliver());
    clock.until_waiting(2);
    clock.step(picked - Duration::from_millis(1));
    assert_eq!(clock.waiting(), 2, "not yet");
    clock.step(Duration::from_millis(1));
    answered.join().unwrap();
}

/// What it does is said as a Cast device says it.
#[test]
fn what_plays_is_said_as_a_cast_device_says_it() {
    let now = Instant::now();
    let mut session = Session::default();
    let says = |session: &Session, now| {
        let says = said(session, now);
        (says.state, says.position, says.duration)
    };
    let idle = |why| PlayerState::Idle(why);
    assert_eq!(says(&session, now), (idle(None), 0.0, None));
    session.queue = vec![Item {
        uuid: None,
        url: "http://192.0.2.1/film.mp4".into(),
        position: Start::Seconds(3.0),
    }];
    session.rate = 1.0;
    assert_eq!(says(&session, now), (PlayerState::Buffering, 3.0, None));
    session.rate = 0.0;
    assert_eq!(says(&session, now), (PlayerState::Paused, 3.0, None));

    session.rate = 1.0;
    session.playback = Some(playback(10.0, 3.0, 1.0, now));
    let later = now + Duration::from_secs(2);
    let lasts = Some(10.0);
    assert_eq!(says(&session, later), (PlayerState::Playing, 5.0, lasts));
    session.playback.as_mut().unwrap().playhead.waiting = true;
    assert_eq!(says(&session, later), (PlayerState::Buffering, 3.0, lasts));
    session.playback = Some(playback(10.0, 10.0, 1.0, now));
    assert_eq!(says(&session, now), (FINISHED, 10.0, lasts));
    let mut failed = playback(10.0, 4.0, 1.0, now);
    failed.failed = Some(loader::Failed {
        name: "film.mp4".into(),
        error: crate::fetch::Error::Status(404),
    });
    session.playback = Some(failed);
    let error = idle(Some(IdleReason::Error));
    assert_eq!(says(&session, now), (error, 4.0, lasts));
}
