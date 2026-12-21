use std::net::Ipv4Addr;
use std::time::Duration;

use futures::channel::mpsc::UnboundedReceiver;
use network::events::wait;
use peers::{Changes, Codec, Hdr, Paired, Pick, Sender, Subtitles};

use super::*;
use crate::speaker::RATE;
use crate::speed::{Set, Speed};
use crate::testing::{Answer, Scratch, Served};

/// It, open at loopback; what it shows, and what's told as that changes.
struct Receiving {
    plays: Plays,
    shown: Arc<Shown<Session>>,
    changed: UnboundedReceiver<()>,
}

impl Receiving {
    /// As `identity`, kept in `folder`, by `clock`.
    fn start(identity: PlaysIdentity, folder: Option<Folder>, clock: Clock) -> Self {
        let (nudge, changed) = futures::channel::mpsc::unbounded();
        let shown = Shown::new(Session::default(), nudge);
        let plays = Plays::start(
            identity,
            kept::plays_default(),
            Ipv4Addr::LOCALHOST.into(),
            folder,
            Arc::clone(&shown),
            Arc::new(Network::new(Speed::Unlimited)),
            RATE,
            clock,
        )
        .unwrap();
        Self {
            plays,
            shown,
            changed,
        }
    }

    /// A new one, kept nowhere, by the system's clock.
    fn new() -> Self {
        Self::start(PlaysIdentity::new(), None, Clock::system())
    }

    fn addresses(&self) -> Vec<SocketAddr> {
        vec![(Ipv4Addr::LOCALHOST, self.plays.port()).into()]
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

    /// Who it is once `done` says so of that, as it changes.
    fn until_kept(&mut self, done: impl Fn(&PlaysIdentity) -> bool) -> PlaysIdentity {
        loop {
            let identity = self.plays.identity();
            if done(&identity) {
                return identity;
            }
            block_on(self.changed.next()).expect("still shown");
        }
    }

    /// Paired, as the Plays called `name`, with the PIN it shows; once
    /// it's kept.
    fn pair(&mut self, name: &str) -> Paired {
        let pairing = peers::pair(&self.addresses(), name).unwrap();
        let pin = self.until(|session| session.pin.is_some()).pin.unwrap();
        let paired = pairing.finish(&pin).unwrap();
        self.until_kept(|identity| ids(identity).contains(&paired.id));
        paired
    }

    fn connect(&self, paired: &Paired, name: &str) -> (Sender, Heard<Event>) {
        Sender::connect(&self.addresses(), paired, name, "1.0").unwrap()
    }

    /// A sender called `name`, paired and connected.
    fn sender(&mut self, name: &str) -> (Sender, Heard<Event>) {
        let paired = self.pair(name);
        self.connect(&paired, name)
    }
}

/// The ids of the senders paired, oldest first.
fn ids(identity: &PlaysIdentity) -> Vec<String> {
    identity
        .senders
        .iter()
        .map(|(sender, _)| sender.id.clone())
        .collect()
}

/// How long each segment of the streams served lasts.
const SEGMENT: f64 = 2.0;

/// A stream of `segments` segments, served at `video.m3u8`.
fn stream(segments: usize) -> Served {
    let served = Served::start();
    let mut playlist = String::from(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n",
    );
    for at in 0..segments {
        playlist.push_str(&format!("#EXTINF:{SEGMENT:.3},\n{at}.m4s\n"));
        served.answer(&format!("{at}.m4s"), Answer::media(1_000));
    }
    playlist.push_str("#EXT-X-ENDLIST\n");
    served.answer("video.m3u8", Answer::playlist(&playlist));
    served.answer("init.mp4", Answer::media(1_000));
    served
}

/// Whether all of what plays is loaded, and it waits for no more.
fn loaded(session: &Session) -> bool {
    session
        .playback
        .as_ref()
        .is_some_and(|playback| playback.to_end && !playback.playhead.waiting)
}

/// Why it refused, of what `asked` gave.
fn refused(asked: peers::Result<()>) -> String {
    match asked {
        Err(peers::Error::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

/// A sender pairs with the PIN shown, which shows the name it says while
/// it pairs, and it's kept by that name: started again from what's kept,
/// it's the same Plays, which lets the sender in without pairing again.
#[test]
fn a_sender_paired_with_the_pin_shown_stays_paired_after_a_restart() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let identity = kept::plays_identity(&folder);
    let mut receiving = Receiving::start(identity, Some(folder.clone()), Clock::system());
    let pairing = peers::pair(&receiving.addresses(), "Laptop").unwrap();
    let shown = receiving.until(|session| session.pin.is_some());
    assert_eq!(shown.pairing.as_deref(), Some("Laptop"));
    let paired = pairing.finish(&shown.pin.unwrap()).unwrap();
    assert_eq!(paired.accessory, receiving.plays.id());
    let kept = receiving.until_kept(|identity| !identity.senders.is_empty());
    assert_eq!(ids(&kept), std::slice::from_ref(&paired.id));
    assert_eq!(kept.senders[0].1.as_deref(), Some("Laptop"));
    let shown = receiving.until(|session| session.pin.is_none());
    assert_eq!(shown.pairing, None, "shown while it pairs");
    let id = receiving.plays.id().to_owned();
    drop(receiving);

    let again = Receiving::start(kept::plays_identity(&folder), Some(folder), Clock::system());
    assert_eq!(again.plays.id(), id, "the same Plays");
    again.connect(&paired, "Laptop");
}

/// A sender paired again, by the same id, is kept once, as it paired
/// last.
#[test]
fn a_sender_paired_again_is_kept_as_it_paired_last() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let identity = kept::plays_identity(&folder);
    let receiving = Receiving::start(identity, Some(folder.clone()), Clock::system());
    let sender = |key| Controller {
        id: "3F2A1B0C".into(),
        key: [key; 32],
    };
    let owner = &receiving.plays.owner;
    owner.paired(sender(1), Some("Laptop".into()));
    owner.paired(sender(2), None);
    let again = vec![(sender(2), None)];
    assert_eq!(receiving.plays.identity().senders, again);
    assert_eq!(kept::plays_identity(&folder).senders, again, "kept");
}

/// A wrong PIN pairs no one, and the PIN is shown no more.
#[test]
fn a_wrong_pin_pairs_no_one() {
    let mut receiving = Receiving::new();
    let pairing = peers::pair(&receiving.addresses(), "Laptop").unwrap();
    let pin = receiving
        .until(|session| session.pin.is_some())
        .pin
        .unwrap();
    let wrong: String = pin
        .chars()
        .map(|digit| if digit == '0' { '1' } else { '0' })
        .collect();
    let finished = pairing.finish(&wrong);
    assert!(
        matches!(finished, Err(peers::Error::Pairing(_))),
        "{finished:?}"
    );
    receiving.until(|session| session.pin.is_none() && session.pairing.is_none());
    assert!(receiving.plays.identity().senders.is_empty());
}

/// A sender connected by another name is kept by that name from then on.
#[test]
fn a_sender_is_kept_by_the_name_it_says_last() {
    let mut receiving = Receiving::new();
    let paired = receiving.pair("Laptop");
    let (_sender, _events) = receiving.connect(&paired, "Den laptop");
    let kept =
        receiving.until_kept(|identity| identity.senders[0].1.as_deref() == Some("Den laptop"));
    assert_eq!(ids(&kept), [paired.id]);
}

/// What a sender casts plays, and once it played to its end the sender is
/// told so, once: paused there, it's told no more. Played again, it's
/// told again: at once, played where it ends, or as it gets there again,
/// sought back.
#[test]
fn a_sender_is_told_once_that_what_it_cast_played_to_its_end() {
    let served = stream(2);
    let clock = Clock::stepped(Instant::now());
    let mut receiving = Receiving::start(PlaysIdentity::new(), None, clock.clone());
    let (sender, mut events) = receiving.sender("Laptop");
    sender
        .load(&Load::new(served.url("video.m3u8").as_str()))
        .unwrap();
    let shown = receiving.until(loaded);
    assert_eq!(shown.sender.as_deref(), Some("Laptop (1.0)"));
    let playing = Status {
        state: State::Playing,
        position: 0.0,
        duration: Some(4.0),
        speed: 1.0,
    };
    assert_eq!(sender.status().unwrap(), playing);
    clock.step(Duration::from_secs(4));
    assert_eq!(wait(&mut events), Some(Event::Ended));
    assert_eq!(sender.status().unwrap().state, State::Ended);

    sender.pause().unwrap();
    receiving.until(|session| {
        session
            .playback
            .as_ref()
            .is_some_and(|playback| playback.playhead.rate == 0.0)
    });
    // What it told came before the answer to this.
    sender.status().unwrap();
    assert!(events.try_recv().is_err(), "told once");

    sender.play().unwrap();
    assert_eq!(wait(&mut events), Some(Event::Ended), "played");
    sender.seek(0.0).unwrap();
    receiving.until(|session| {
        session.playback.as_ref().is_some_and(|playback| {
            let playhead = playback.playhead;
            playhead.rate == 1.0 && playhead.position == 0.0 && !playhead.waiting
        })
    });
    assert_eq!(sender.status().unwrap(), playing);
    clock.step(Duration::from_secs(4));
    assert_eq!(wait(&mut events), Some(Event::Ended), "sought");
}

/// Play, pause and seek go to what plays, and its status says so: where
/// it is, by its clock.
#[test]
fn play_pause_and_seek_go_to_what_plays() {
    let served = stream(3);
    let clock = Clock::stepped(Instant::now());
    let mut receiving = Receiving::start(PlaysIdentity::new(), None, clock.clone());
    let (sender, _events) = receiving.sender("Laptop");
    let load = Load {
        autoplay: false,
        start: 1.0,
        ..Load::new(served.url("video.m3u8").as_str())
    };
    sender.load(&load).unwrap();
    let status = |state, position| Status {
        state,
        position,
        duration: Some(6.0),
        speed: 1.0,
    };
    receiving.until(loaded);
    assert_eq!(sender.status().unwrap(), status(State::Paused, 1.0));
    let rated = |rate: f64| {
        move |session: &Session| {
            session
                .playback
                .as_ref()
                .is_some_and(|playback| playback.playhead.rate == rate)
        }
    };

    sender.play().unwrap();
    assert_eq!(receiving.shown.get().rate, 1.0);
    receiving.until(rated(1.0));
    clock.step(Duration::from_secs(2));
    assert_eq!(sender.status().unwrap(), status(State::Playing, 3.0));

    sender.seek(5.0).unwrap();
    let position = receiving.shown.get().playing().unwrap().position;
    assert_eq!(position, Start::Seconds(5.0));
    receiving.until(|session| {
        session
            .playback
            .as_ref()
            .is_some_and(|playback| playback.playhead.position == 5.0 && !playback.playhead.waiting)
    });
    assert_eq!(sender.status().unwrap(), status(State::Playing, 5.0));

    sender.pause().unwrap();
    assert_eq!(sender.status().unwrap().state, State::Paused);
    receiving.until(rated(0.0));
}

/// A stream not fetched over HTTP is refused, as PlayCast plays only
/// HTTP's: nothing plays.
#[test]
fn a_stream_not_fetched_over_http_is_refused() {
    let mut receiving = Receiving::new();
    let (sender, _events) = receiving.sender("Laptop");
    for url in [
        "rtsp://192.0.2.1/live",
        "srt://192.0.2.1:9000",
        "udp://239.0.0.1:1234",
        "ftp://192.0.2.1/film.mkv",
    ] {
        assert_eq!(refused(sender.load(&Load::new(url))), ONLY_HTTP, "{url}");
    }
    assert_eq!(sender.status().unwrap(), NOTHING_PLAYS);
    let shown = receiving.shown.get();
    assert_eq!((shown.playing(), &shown.taken), (None, &None));
}

/// What isn't there is told as failed, which ends the cast, though the
/// failure stays shown: what the sender asks next, now or as it connects
/// again, finds nothing it cast playing.
#[test]
fn a_stream_that_is_not_there_is_told_as_failed() {
    let served = Served::start();
    served.answer("video.m3u8", Answer::status(404));
    let mut receiving = Receiving::new();
    let paired = receiving.pair("Laptop");
    let (sender, mut events) = receiving.connect(&paired, "Laptop");
    sender
        .load(&Load::new(served.url("video.m3u8").as_str()))
        .unwrap();
    match wait(&mut events) {
        Some(Event::Failed(why)) => assert!(why.contains("HTTP 404"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(wait(&mut events), None, "the last");
    assert!(matches!(sender.status(), Err(peers::Error::Ended)));
    let shown = receiving.until(|session| session.connections == 0 && session.playback.is_some());
    assert_eq!(shown.sender, None, "gone");
    assert!(shown.playback.unwrap().failed.is_some(), "shown");
    let (again, _events) = receiving.connect(&paired, "Laptop");
    assert_eq!(again.status().unwrap(), NOTHING_PLAYS);
    assert_eq!(refused(again.play()), NOTHING);
}

/// What another sender casts plays in place of what plays: the sender
/// that cast that is told it's replaced, which ends its cast. Cast again
/// by the same sender, it's told nothing.
#[test]
fn what_another_sender_casts_replaces_what_plays() {
    let served = stream(2);
    let url = served.url("video.m3u8");
    let mut receiving = Receiving::new();
    let (first, mut first_events) = receiving.sender("Laptop");
    let (second, _second_events) = receiving.sender("Phone");
    first.load(&Load::new(url.as_str())).unwrap();
    first.load(&Load::new(url.as_str())).unwrap();
    first.status().unwrap();
    second.load(&Load::new(url.as_str())).unwrap();
    assert_eq!(wait(&mut first_events), Some(Event::Replaced));
    assert_eq!(wait(&mut first_events), None, "the last");
    let shown = receiving.until(|session| session.connections == 1);
    assert_eq!(shown.sender.as_deref(), Some("Phone (1.0)"));
    second.pause().unwrap();
    receiving.until(|session| session.playback.is_some());
    assert_eq!(second.status().unwrap().state, State::Paused);
}

/// With nothing it cast playing, what a sender asks of what plays is
/// refused, but its status, which says it ended, and Stop.
#[test]
fn with_nothing_cast_what_is_asked_of_it_is_refused() {
    let mut receiving = Receiving::new();
    let (sender, _events) = receiving.sender("Laptop");
    let asked = [
        sender.play(),
        sender.pause(),
        sender.seek(1.0),
        sender.set_volume(0.5, false),
        sender.set_tracks(Pick::Default, Pick::Stream(1)),
        sender.set_subtitles(None),
        sender.set_changes(&Changes::default()),
    ];
    for asked in asked {
        assert_eq!(refused(asked), NOTHING);
    }
    assert_eq!(sender.status().unwrap(), NOTHING_PLAYS);
    sender.stop();
}

/// What a sender asks of how what it cast plays, as it casts and after,
/// is taken and shown. Asked to step through frames, it pauses; asked
/// for a speed, it says it plays at its own.
#[test]
fn what_a_sender_asks_of_how_it_plays_is_taken_and_shown() {
    let served = stream(2);
    let mut receiving = Receiving::new();
    let (sender, _events) = receiving.sender("Laptop");
    let load = Load {
        volume: 0.5,
        muted: true,
        speed: 1.5,
        audio: Pick::Stream(2),
        subtitles: Some(Subtitles::Stream {
            index: 3,
            forced: false,
        }),
        ..Load::new(served.url("video.m3u8").as_str())
    };
    sender.load(&load).unwrap();
    assert_eq!(receiving.shown.get().taken, Some(Taken::of(&load)));
    let changes = Changes {
        audio_delay: 0.25,
        mirrored: true,
        ..Changes::default()
    };
    let subtitles = Subtitles::File {
        url: served.url("film.srt").to_string(),
        stream: 0,
        forced: true,
        class: None,
    };
    sender.set_volume(0.75, false).unwrap();
    sender.set_tracks(Pick::Stream(1), Pick::Default).unwrap();
    sender.set_subtitles(Some(subtitles.clone())).unwrap();
    sender.set_changes(&changes).unwrap();
    sender.set_speed(2.0).unwrap();
    for forward in [true, true, false] {
        sender.step(forward).unwrap();
    }
    let taken = Taken {
        volume: 0.75,
        muted: false,
        video: Pick::Stream(1),
        audio: Pick::Default,
        subtitles: Some(subtitles),
        changes,
        speed: 2.0,
        stepped: (2, 1),
    };
    assert_eq!(receiving.shown.get().taken, Some(taken));
    let status = sender.status().unwrap();
    assert_eq!((status.state, status.speed), (State::Paused, 1.0));
    sender.set_subtitles(None).unwrap();
    assert_eq!(receiving.shown.get().taken.unwrap().subtitles, None);
}

/// A sender that goes leaves what it cast paused, which no other sender
/// drives or stops: to another, nothing it cast plays.
#[test]
fn a_sender_that_goes_leaves_what_it_cast_paused() {
    let served = stream(2);
    let url = served.url("video.m3u8");
    let mut receiving = Receiving::new();
    let (sender, _events) = receiving.sender("Laptop");
    sender.load(&Load::new(url.as_str())).unwrap();
    let (other, _other_events) = receiving.sender("Phone");
    assert_eq!(other.status().unwrap(), NOTHING_PLAYS);
    let (stopping, _stopping_events) = receiving.sender("Tablet");
    stopping.stop();
    let shown = receiving.until(|session| session.connections == 2);
    assert_eq!(shown.playing().unwrap().url, url.as_str(), "not stopped");
    drop(sender);
    let shown = receiving.until(|session| session.connections == 1);
    assert_eq!((shown.rate, &shown.sender), (0.0, &None));
    assert_eq!(shown.playing().unwrap().url, url.as_str());
    receiving.until(|session| {
        session
            .playback
            .as_ref()
            .is_some_and(|playback| playback.playhead.rate == 0.0)
    });
    assert_eq!(refused(other.play()), NOTHING);
}

/// Stopped, nothing plays, and the sender's connection ends.
#[test]
fn stopped_nothing_plays() {
    let served = stream(2);
    let mut receiving = Receiving::new();
    let (sender, _events) = receiving.sender("Laptop");
    sender
        .load(&Load::new(served.url("video.m3u8").as_str()))
        .unwrap();
    sender.stop();
    let shown = receiving.until(|session| session.connections == 0);
    assert_eq!(shown.playing(), None);
    assert_eq!(
        (shown.playback, shown.screen, shown.taken),
        (None, None, None)
    );
}

/// Forgotten here, a sender is told so, and must pair again.
#[test]
fn a_sender_forgotten_here_must_pair_again() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let identity = kept::plays_identity(&folder);
    let mut receiving = Receiving::start(identity, Some(folder.clone()), Clock::system());
    let paired = receiving.pair("Laptop");
    let (_sender, mut events) = receiving.connect(&paired, "Laptop");
    receiving.plays.forget(&paired.id);
    assert_eq!(wait(&mut events), Some(Event::Forgotten));
    assert!(receiving.plays.identity().senders.is_empty());
    assert!(kept::plays_identity(&folder).senders.is_empty(), "kept");
    let again = Sender::connect(&receiving.addresses(), &paired, "Laptop", "1.0");
    assert!(again.is_err());
}

/// A sender that asks to be forgotten is, and must pair again.
#[test]
fn a_sender_that_asks_to_be_forgotten_is() {
    let mut receiving = Receiving::new();
    let paired = receiving.pair("Laptop");
    let kept = receiving.pair("Phone");
    peers::forget(&receiving.addresses(), &paired).unwrap();
    let identity = receiving.until_kept(|identity| identity.senders.len() == 1);
    assert_eq!(ids(&identity), [kept.id]);
    let again = Sender::connect(&receiving.addresses(), &paired, "Laptop", "1.0");
    assert!(again.is_err());
}

/// Stopping, it refuses what's cast, from a sender still connected.
#[test]
fn stopping_it_refuses_what_is_cast() {
    let served = stream(2);
    let mut receiving = Receiving::new();
    let (sender, _events) = receiving.sender("Laptop");
    receiving.plays.owner.stop();
    let load = Load::new(served.url("video.m3u8").as_str());
    assert_eq!(refused(sender.load(&load)), CLOSING);
    let shown = receiving.shown.get();
    assert_eq!((shown.playing(), &shown.sender), (None, &None));
}

/// Dropped, it takes no more senders, and those connected are let go of.
#[test]
fn dropped_it_takes_no_more_senders() {
    let mut receiving = Receiving::new();
    let paired = receiving.pair("Laptop");
    let (_sender, mut events) = receiving.connect(&paired, "Laptop");
    let addresses = receiving.addresses();
    drop(receiving);
    assert_eq!(wait(&mut events), Some(Event::Gone));
    assert!(Sender::connect(&addresses, &paired, "Laptop", "1.0").is_err());
}

/// What an advert a test reads holds: what it's advertised as, how many
/// times its TXT record was set, and whether it refuses that.
#[derive(Default)]
struct Record {
    service: Option<Service>,
    set: usize,
    refuses: bool,
}

#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<Record>>);

impl Recorded {
    /// It started, as `announce_with` starts it.
    fn start(&self, host: &str, service: Service) -> Result<Box<dyn Advertised>, AdvertError> {
        assert!(
            host.starts_with("playcast-") && host.ends_with(".local."),
            "{host}"
        );
        lock(&self.0).service = Some(service);
        Ok(Box::new(self.clone()))
    }

    fn service(&self) -> Service {
        lock(&self.0).service.clone().expect("advertised")
    }
}

impl Advertised for Recorded {
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError> {
        let mut record = lock(&self.0);
        record.service.as_mut().expect("advertised").instance = instance.to_owned();
        Ok(())
    }

    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError> {
        let mut record = lock(&self.0);
        if record.refuses {
            return Err(AdvertError::Txt("refused".into()));
        }
        record.set += 1;
        record.service.as_mut().expect("advertised").txt = txt
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        Ok(())
    }
}

/// It's advertised as a Plays, by the name given, at its port, with its
/// id and what it says it can do; renamed, the same advert goes by the
/// new name.
#[test]
fn it_is_advertised_as_a_plays_that_can_do_what_it_says() {
    let mut receiving = Receiving::new();
    let recorded = Recorded::default();
    let plays = &mut receiving.plays;
    plays
        .announce_with("Den", |host, service| recorded.start(host, service))
        .unwrap();
    let service = recorded.service();
    assert_eq!(service, plays.service("Den"));
    assert_eq!(service.kind, peers::SERVICE);
    assert_eq!(service.port, plays.port());
    let txt = |key: &str| {
        service
            .txt
            .iter()
            .find(|(said, _)| said == key)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(txt("id"), Some(plays.id()));
    assert_eq!(txt("v"), Some(VERSION));
    assert_eq!(Capabilities::from_txt(txt), kept::plays_default());

    plays
        .announce_with("Kitchen", |_, _| panic!("advertised once"))
        .unwrap();
    assert_eq!(recorded.service().instance, "Kitchen");
}

/// What it says it can do, changed, is advertised at once; the same
/// again, it's not advertised again. Where the advert refuses it, it says
/// what it did.
#[test]
fn what_it_can_do_is_advertised_again_as_it_changes() {
    let mut receiving = Receiving::new();
    let recorded = Recorded::default();
    let plays = &mut receiving.plays;
    plays
        .announce_with("Den", |host, service| recorded.start(host, service))
        .unwrap();
    let changed = Capabilities {
        decodes: [Codec::H264].into(),
        hdr: [Hdr::Hlg].into(),
        screen: Some((1920, 1080)),
        channels: None,
    };
    plays.set_capabilities(changed.clone()).unwrap();
    assert_eq!(
        recorded.service().txt,
        peers::advert(plays.id(), VERSION, &changed)
    );
    assert_eq!(plays.service("Den").txt, recorded.service().txt);
    plays.set_capabilities(changed.clone()).unwrap();
    assert_eq!(lock(&recorded.0).set, 1, "the same isn't said again");

    lock(&recorded.0).refuses = true;
    assert!(plays.set_capabilities(kept::plays_default()).is_err());
    let said = peers::advert(plays.id(), VERSION, &changed);
    assert_eq!(plays.service("Den").txt, said, "as it said");
    lock(&recorded.0).refuses = false;
    plays.set_capabilities(kept::plays_default()).unwrap();
    let txt = recorded.service().txt;
    assert_eq!(
        txt,
        peers::advert(plays.id(), VERSION, &kept::plays_default())
    );
}

/// Not advertised, what it says it can do changes all the same.
#[test]
fn what_it_can_do_changes_though_it_is_not_advertised() {
    let mut receiving = Receiving::new();
    let none = Capabilities::default();
    receiving.plays.set_capabilities(none.clone()).unwrap();
    let txt = receiving.plays.service("Den").txt;
    assert_eq!(txt, peers::advert(receiving.plays.id(), VERSION, &none));
}

/// What a test makes a player show: of `duration` seconds, all loaded,
/// at `position` and `rate` from `now`.
fn playback(duration: f64, position: f64, rate: f64, now: Instant) -> Playback {
    let url = Url::parse("http://192.0.2.1/video.m3u8").unwrap();
    let set = Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let start = loader::Start::Seconds(position);
    let mut playback = Loader::new(Client::default(), url, start, rate, None, set, now).playback();
    playback.duration = Some(duration);
    playback.to_end = true;
    playback.playhead.waiting = false;
    playback
}

/// What plays is said as Plays says it: opening till it's shown, at where
/// it was told to start; ended at its end, paused or not; paused as told;
/// waiting for more; or playing.
#[test]
fn what_plays_is_said_as_plays_says_it() {
    let now = Instant::now();
    let mut session = Session {
        queue: vec![Item {
            uuid: None,
            url: "http://192.0.2.1/video.m3u8".into(),
            position: Start::Seconds(3.0),
        }],
        rate: 1.0,
        ..Session::default()
    };
    let status = |state, position, duration| Status {
        state,
        position,
        duration,
        speed: 1.0,
    };
    assert_eq!(said(&session, now), status(State::Buffering, 3.0, None));
    session.playback = Some(playback(10.0, 3.0, 1.0, now));
    let later = now + Duration::from_secs(2);
    assert_eq!(
        said(&session, later),
        status(State::Playing, 5.0, Some(10.0))
    );
    session.playback.as_mut().unwrap().playhead.waiting = true;
    assert_eq!(
        said(&session, later),
        status(State::Buffering, 3.0, Some(10.0))
    );
    session.rate = 0.0;
    assert_eq!(
        said(&session, later),
        status(State::Paused, 3.0, Some(10.0))
    );
    session.playback = Some(playback(10.0, 10.0, 0.0, now));
    assert_eq!(said(&session, now), status(State::Ended, 10.0, Some(10.0)));
    session.rate = 1.0;
    session.playback = Some(playback(10.0, 9.0, 1.0, now));
    let end = now + Duration::from_secs(1);
    assert_eq!(said(&session, end), status(State::Ended, 10.0, Some(10.0)));
}
