use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::Duration;

use airplay::{
    Credentials, Error, Features, Pairing, PasswordPairing, PinPairing, PlaybackState, Record,
    Screen, Sender, VideoSession,
};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;

use super::*;
use crate::device::Device;
use crate::fetch;
use crate::loader::Ranges;
use crate::speaker::RATE;
use crate::speed::{Late, Set, Speed};
use crate::testing::{Answer, Scratch, Served};

fn settings(device: Device, sign_in: SignIn) -> Settings {
    Settings {
        device,
        sign_in,
        password: "secret".into(),
        ..Settings::default()
    }
}

/// It, at loopback, as `identity`, keeping it in `folder`; and what it
/// shows.
fn start(
    settings: &Settings,
    identity: Identity,
    folder: Option<Folder>,
) -> (AirPlay, Arc<Shown<Session>>) {
    let (nudge, _) = futures::channel::mpsc::unbounded();
    let session = Shown::new(Session::default(), nudge);
    let at = Ipv4Addr::LOCALHOST.into();
    let network = Arc::new(Network::new(Speed::Unlimited));
    let airplay = AirPlay::start(
        settings,
        identity,
        at,
        folder,
        Arc::clone(&session),
        network,
        RATE,
    )
    .unwrap();
    (airplay, session)
}

/// It, open at loopback, acting as `device`, fetching through `network`;
/// what it shows, and what's told as that changes.
struct Playing {
    airplay: AirPlay,
    shown: Arc<Shown<Session>>,
    changed: UnboundedReceiver<()>,
}

impl Playing {
    fn start(device: Device, network: Arc<Network>) -> Self {
        let (nudge, changed) = futures::channel::mpsc::unbounded();
        let shown = Shown::new(Session::default(), nudge);
        let settings = settings(device, SignIn::Open);
        let at = Ipv4Addr::LOCALHOST.into();
        let airplay = AirPlay::start(
            &settings,
            Identity::new(),
            at,
            None,
            Arc::clone(&shown),
            network,
            RATE,
        )
        .unwrap();
        Self {
            airplay,
            shown,
            changed,
        }
    }

    /// What it shows once `done` says so of what plays, as it changes.
    fn until(&mut self, done: impl Fn(&Playback) -> bool) -> Playback {
        loop {
            if let Some(playback) = self.shown.get().playback.filter(&done) {
                return playback;
            }
            futures::executor::block_on(self.changed.next()).expect("still shown");
        }
    }
}

/// How long each segment of the streams served lasts.
const SEGMENT: f64 = 2.0;

/// A stream of `segments` segments, served at `video.m3u8`, each answered
/// as `segment` says.
fn stream(segments: usize, segment: &Answer) -> Served {
    let served = Served::start();
    let mut playlist = String::from(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n",
    );
    for at in 0..segments {
        playlist.push_str(&format!("#EXTINF:{SEGMENT:.3},\n{at}.m4s\n"));
        served.answer(&format!("{at}.m4s"), segment.clone());
    }
    playlist.push_str("#EXT-X-ENDLIST\n");
    served.answer("video.m3u8", Answer::playlist(&playlist));
    served.answer("init.mp4", Answer::media(1_000));
    served
}

/// What a player shows, as a test makes it: of `duration` seconds, at
/// `position` and `rate` from `now`, with what's `loaded`.
fn playback(duration: f64, position: f64, rate: f64, loaded: (f64, f64), now: Instant) -> Playback {
    let url = Url::parse("http://192.0.2.1/video.m3u8").unwrap();
    let set = Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let start = loader::Start::Seconds(position);
    let mut playback = Loader::new(Client::default(), url, start, rate, None, set, now).playback();
    playback.duration = Some(duration);
    playback.playhead.waiting = false;
    let mut ranges = Ranges::default();
    ranges.add(loaded.0, loaded.1);
    playback.loaded = ranges;
    playback
}

/// It as Plays finds it, from what it announces.
fn found(airplay: &AirPlay) -> airplay::Device {
    let at = airplay.address();
    let record = |service: Service| Record {
        instance: service.instance,
        addresses: vec![at.ip()],
        port: service.port,
        txt: service.txt.into_iter().collect::<HashMap<_, _>>(),
    };
    let mut services = airplay.services("Test TV").into_iter().map(record);
    let (airplay, raop) = (services.next(), services.next());
    airplay::Device::from_records(airplay.as_ref(), raop.as_ref()).expect("a receiver")
}

fn sender() -> Sender {
    Sender::new("Plays test")
}

/// A session with `credentials`, let in or not.
fn connect(airplay: &AirPlay, credentials: Option<&Credentials>) -> airplay::Result<VideoSession> {
    VideoSession::connect(&found(airplay), credentials, &sender()).map(|(session, _)| session)
}

/// Pair with the PIN it shows, as typed in Plays.
fn pair(airplay: &AirPlay, session: &Shown<Session>) -> Credentials {
    let pairing = PinPairing::start(&found(airplay)).unwrap();
    let pin = session.get().pin.expect("a PIN shown");
    pairing.finish(&pin).unwrap()
}

/// Plays sees each device as the one it acts as: its model, whether it's
/// AirPlay 2's, and how a sender signs in.
#[test]
fn each_device_says_what_it_is_as_plays_reads_it() {
    for device in Device::AIRPLAY {
        for sign_in in SignIn::ALL {
            let (airplay, _) = start(&settings(device, sign_in), Identity::new(), None);
            let found = found(&airplay);
            let what = format!("{device:?} with {sign_in:?}");
            assert_eq!(found.name, "Test TV", "{what}");
            assert_eq!(found.model, device.model(), "{what}");
            assert_eq!(found.id, airplay.identity().id.replace(':', ""), "{what}");
            assert!(found.shows_video(), "{what}");
            // An Apple TV says it with AirPlay video's first bit, a TV with
            // AirPlay 2 built in with its second alone.
            let first = found.features.has(Features::VIDEO);
            assert_eq!(first, device != Device::AirPlayTv, "{what}");
            let airplay2 = device != Device::AppleTv3;
            assert_eq!(found.airplay2(), airplay2, "{what}");
            let pairing = match sign_in {
                SignIn::Pin => Pairing::Pin,
                SignIn::Password => Pairing::Password,
                SignIn::Open if airplay2 => Pairing::Transient,
                SignIn::Open => Pairing::None,
            };
            assert_eq!(found.pairing(), pairing, "{what}");
        }
    }
}

/// A sender pairs with the PIN shown, and the pairing is kept: started
/// again from what's kept, it lets the sender in without pairing again.
#[test]
fn a_sender_paired_with_the_pin_shown_stays_paired_after_a_restart() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let settings = settings(Device::AppleTv4k, SignIn::Pin);
    let identity = kept::airplay_identity(&folder);
    let (airplay, session) = start(&settings, identity, Some(folder.clone()));
    let credentials = pair(&airplay, &session);
    assert_eq!(session.get().pin, None, "gone once paired");
    assert_eq!(paired_ids(&airplay.identity()), [credentials.id()]);
    drop(airplay);

    let (again, _) = start(&settings, kept::airplay_identity(&folder), Some(folder));
    assert_eq!(paired_ids(&again.identity()), [credentials.id()]);
    connect(&again, Some(&credentials)).unwrap().stop();
}

/// Forgotten, a sender must pair again, after a restart too.
#[test]
fn a_forgotten_sender_must_pair_again() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let settings = settings(Device::AppleTvHd, SignIn::Pin);
    let (airplay, session) = start(&settings, Identity::new(), Some(folder.clone()));
    let credentials = pair(&airplay, &session);
    let other = pair(&airplay, &session);
    airplay.forget(credentials.id());
    assert_eq!(paired_ids(&airplay.identity()), [other.id()]);
    let refused = connect(&airplay, Some(&credentials));
    assert!(
        matches!(refused, Err(Error::Forgotten(_))),
        "{:?}",
        refused.err()
    );
    drop(airplay);

    let (again, _) = start(&settings, kept::airplay_identity(&folder), Some(folder));
    let refused = connect(&again, Some(&credentials));
    assert!(
        matches!(refused, Err(Error::Forgotten(_))),
        "{:?}",
        refused.err()
    );
    connect(&again, Some(&other)).unwrap().stop();
}

/// A sender signs in with its password, and with no other; one changed
/// is asked for from then on. An Apple TV 3 asks for it by HTTP Digest,
/// as a session starts.
#[test]
fn a_sender_signs_in_with_the_password_alone() {
    for device in [Device::AppleTv4k, Device::AppleTv3] {
        let (airplay, session) = start(&settings(device, SignIn::Password), Identity::new(), None);
        let sign_in = |password: &str| {
            PasswordPairing::start(&found(&airplay))
                .and_then(|pairing| pairing.finish(password))
                .and_then(|credentials| connect(&airplay, Some(&credentials)))
                .map(VideoSession::stop)
        };
        assert!(sign_in("wrong").is_err(), "{device:?}");
        sign_in("secret").unwrap();
        assert_eq!(session.get().pin, None, "{device:?} shows none");

        airplay.change_password("changed");
        assert!(sign_in("secret").is_err(), "{device:?}");
        sign_in("changed").unwrap();
    }
}

/// Open, it lets any sender in, AirPlay 1's and 2's.
#[test]
fn an_open_device_lets_any_sender_in() {
    for device in Device::AIRPLAY {
        let (airplay, session) = start(&settings(device, SignIn::Open), Identity::new(), None);
        connect(&airplay, None).unwrap().stop();
        assert!(airplay.identity().paired.is_empty(), "{device:?}");
        assert_eq!(session.get().pin, None, "{device:?}");
    }
}

/// Whether it plays: it has what plays, and moves on. It's told to after
/// it's told what.
fn plays(playback: &Playback) -> bool {
    playback.ready() && playback.playhead.rate == 1.0
}

/// A sender casts: it shows who, what and from where; it fetches it from
/// where it was told, and says it plays it.
#[test]
fn a_sender_casts_and_it_plays_what_it_fetches() {
    let served = stream(10, &Answer::media(100_000));
    for device in [Device::AppleTv4k, Device::AppleTv3] {
        let mut playing = Playing::start(device, Arc::new(Network::new(Speed::Unlimited)));
        let mut session = connect(&playing.airplay, None).unwrap();
        let sender = playing.shown.get().sender.unwrap_or_default();
        assert!(sender.starts_with("Plays test"), "{device:?}: {sender}");
        let url = served.url("video.m3u8");
        session.play(url.as_str(), 12.0, Some(20.0), true).unwrap();
        let told = playing.shown.get();
        let item = told.playing().expect("told to play");
        assert_eq!(item.url, url.as_str(), "{device:?}");
        let position = match item.position {
            Start::Seconds(seconds) => seconds,
            Start::Share(share) => share * 20.0,
        };
        assert!((position - 12.0).abs() < 0.01, "{device:?}: {position}");
        let played = playing.until(plays);
        assert!(played.position(Instant::now()) >= 12.0, "{device:?}");
        assert!(playing.shown.get().screen.is_some(), "{device:?}");
        let info = session.playback_info().unwrap();
        assert_eq!(info.state, PlaybackState::Playing, "{device:?}");
        assert_eq!(info.duration, Some(20.0), "{device:?}");
        assert!(info.position >= 12.0, "{device:?}: {}", info.position);
        let asked: Vec<_> = served.asked().into_iter().map(|(path, _)| path).collect();
        assert!(asked.contains(&"/6.m4s".to_owned()), "from 12 s: {asked:?}");
        assert!(
            !asked.contains(&"/5.m4s".to_owned()),
            "not before: {asked:?}"
        );
        session.stop();
        assert_eq!(playing.shown.get().playback, None, "{device:?}");
        assert_eq!(playing.shown.get().screen, None, "{device:?}");
    }
}

/// What another sender casts plays in place of what plays: the one before
/// is let go of, and nothing it cast is left.
#[test]
fn what_another_sender_casts_replaces_what_plays() {
    let served = stream(10, &Answer::media(100_000));
    let url = served.url("video.m3u8");
    for device in [Device::AppleTv4k, Device::AppleTv3] {
        let mut playing = Playing::start(device, Arc::new(Network::new(Speed::Unlimited)));
        let mut first = connect(&playing.airplay, None).unwrap();
        first.play(url.as_str(), 12.0, Some(20.0), true).unwrap();
        playing.until(plays);
        let phone = Sender::new("Phone");
        let (mut second, _events) =
            VideoSession::connect(&found(&playing.airplay), None, &phone).unwrap();
        let shown = playing.shown.get();
        assert_eq!(shown.playing(), None, "{device:?}");
        assert_eq!(shown.playback, None, "{device:?}");
        assert!(first.pause().is_err(), "{device:?}: let go of");

        second.play(url.as_str(), 4.0, Some(20.0), true).unwrap();
        let played = playing.until(plays);
        assert!(played.position(Instant::now()) < 12.0, "{device:?}");
        let shown = playing.shown.get();
        assert_eq!(shown.queue.len(), 1, "{device:?}");
        let sender = shown.sender.unwrap_or_default();
        assert!(sender.starts_with("Phone"), "{device:?}: {sender}");
        second.stop();
    }
}

/// Paused, it says it's paused; at its end, that it ended.
#[test]
fn paused_it_says_so_and_at_its_end_that_it_ended() {
    let served = stream(5, &Answer::media(10_000));
    for device in [Device::AppleTv4k, Device::AppleTv3] {
        let mut playing = Playing::start(device, Arc::new(Network::new(Speed::Unlimited)));
        let mut session = connect(&playing.airplay, None).unwrap();
        let url = served.url("video.m3u8");
        session.play(url.as_str(), 0.0, Some(10.0), false).unwrap();
        playing.until(|playback| playback.ready() && playback.playhead.rate == 0.0);
        let info = session.playback_info().unwrap();
        assert_eq!(info.state, PlaybackState::Paused, "{device:?}");
        session.seek(10.0).unwrap();
        playing.until(|playback| playback.to_end && playback.playhead.position == 10.0);
        let info = session.playback_info().unwrap();
        assert_eq!(info.state, PlaybackState::Ended, "{device:?}");
        session.stop();
    }
}

/// What can't be fetched fails it, as Plays reads it: in the domain and
/// with the code of the same failure on Apple's platforms.
#[test]
fn what_is_not_there_fails_as_plays_reads_it() {
    let served = stream(5, &Answer::status(404));
    for device in [Device::AppleTv4k, Device::AppleTv3] {
        let mut playing = Playing::start(device, Arc::new(Network::new(Speed::Unlimited)));
        let mut session = connect(&playing.airplay, None).unwrap();
        session
            .play(served.url("video.m3u8").as_str(), 0.0, Some(10.0), true)
            .unwrap();
        playing.until(|playback| playback.failed.is_some());
        let why = match session.playback_info() {
            Err(Error::Unplayable(why)) => why,
            other => panic!("{device:?}: {other:?}"),
        };
        assert_eq!(why, "NSURLErrorDomain -1100", "{device:?}");
        session.stop();
    }
}

/// On a cut network, nothing comes and it waits; connected again, it
/// plays.
#[test]
fn on_a_cut_network_it_waits_till_it_is_connected_again() {
    let served = stream(5, &Answer::media(10_000));
    let network = Arc::new(Network::new(Speed::Unlimited));
    network.set_cut(true);
    let mut playing = Playing::start(Device::AppleTv4k, Arc::clone(&network));
    let mut session = connect(&playing.airplay, None).unwrap();
    session
        .play(served.url("video.m3u8").as_str(), 0.0, Some(10.0), true)
        .unwrap();
    playing.until(|_| true);
    let info = session.playback_info().unwrap();
    assert_eq!(info.state, PlaybackState::Loading);
    network.set_cut(false);
    playing.until(plays);
    let info = session.playback_info().unwrap();
    assert_eq!(info.state, PlaybackState::Playing);
    session.stop();
}

/// What it says of what plays is what an Apple TV says: where it is, how
/// long it lasts, what's loaded and what may be sought, whether it waits
/// for more, and, at the end, paused there.
#[test]
fn it_says_what_plays_as_an_apple_tv_says_it() {
    let now = Instant::now();
    let mut said = Dictionary::new();
    super::said(&mut said, &playback(60.0, 10.0, 1.0, (0.0, 40.0), now), now);
    let real = |key: &str| said.get(key).and_then(Value::as_real);
    let flag = |key: &str| said.get(key).and_then(Value::as_boolean);
    assert_eq!(real("rate"), Some(1.0));
    assert_eq!(real("position"), Some(10.0));
    assert_eq!(real("duration"), Some(60.0));
    assert_eq!(flag("readyToPlay"), Some(true));
    assert_eq!(flag("playbackBufferEmpty"), Some(false));
    assert_eq!(flag("playbackBufferFull"), Some(true), "30 s ahead");
    assert_eq!(flag("playbackLikelyToKeepUp"), Some(true));
    let ranges = |key: &str| {
        let ranges = said.get(key).and_then(Value::as_array).cloned().unwrap();
        ranges
            .iter()
            .map(|range| {
                let range = range.as_dictionary().unwrap();
                let at = |key: &str| range.get(key).and_then(Value::as_real).unwrap();
                (at("start"), at("duration"))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(ranges("loadedTimeRanges"), [(0.0, 40.0)]);
    assert_eq!(ranges("seekableTimeRanges"), [(0.0, 60.0)]);
    assert_eq!(said.get("error"), None);

    let mut short = playback(60.0, 10.0, 1.0, (0.0, 12.0), now);
    short.throughput = Some(1.0);
    short.bitrate = Some(2.0);
    let mut said = Dictionary::new();
    super::said(&mut said, &short, now);
    let flag = |key: &str| said.get(key).and_then(Value::as_boolean);
    assert_eq!(flag("playbackBufferFull"), Some(false));
    assert_eq!(
        flag("playbackLikelyToKeepUp"),
        Some(false),
        "2 s ahead, slower"
    );
    assert_eq!(flag("playbackBufferEmpty"), Some(false));

    let mut ended = playback(60.0, 60.0, 1.0, (0.0, 60.0), now);
    ended.to_end = true;
    let mut said = Dictionary::new();
    super::said(&mut said, &ended, now);
    assert_eq!(said.get("rate").and_then(Value::as_real), Some(0.0));
    assert_eq!(said.get("position").and_then(Value::as_real), Some(60.0));
}

/// Each way a fetch fails is said with the code of the failure it is on
/// Apple's platforms, and stops it being ready.
#[test]
fn a_failure_is_said_with_its_code() {
    let now = Instant::now();
    for (error, code) in [
        (fetch::Error::Status(404), -1100),
        (fetch::Error::Status(410), -1011),
        (fetch::Error::Status(503), -1011),
        (fetch::Error::Failed("refused".into()), -1004),
        (fetch::Error::Unreadable("not a playlist".into()), -1017),
    ] {
        let mut failed = playback(60.0, 0.0, 1.0, (0.0, 10.0), now);
        failed.failed = Some(Failed {
            name: "3.m4s".into(),
            error: error.clone(),
        });
        let mut said = Dictionary::new();
        super::said(&mut said, &failed, now);
        let error_said = said.get("error").and_then(Value::as_dictionary).unwrap();
        let field = |key: &str| error_said.get(key).cloned();
        assert_eq!(
            field("domain"),
            Some("NSURLErrorDomain".into()),
            "{error:?}"
        );
        assert_eq!(
            field("code").and_then(|code| code.as_signed_integer()),
            Some(code),
            "{error:?}"
        );
        assert_eq!(
            said.get("readyToPlay").and_then(Value::as_boolean),
            Some(false)
        );
    }
}

/// A TV with AirPlay built in says what its screen shows before pairing;
/// an Apple TV says nothing.
#[test]
fn a_tv_with_airplay_built_in_says_its_screen_before_pairing() {
    let (tv, _) = start(
        &settings(Device::AirPlayTv, SignIn::Pin),
        Identity::new(),
        None,
    );
    let screen = Screen::ask(&found(&tv)).expect("its screen");
    assert_eq!(screen.max_size, Some((3840, 2160)));
    let (apple_tv, _) = start(
        &settings(Device::AppleTv4k, SignIn::Pin),
        Identity::new(),
        None,
    );
    assert_eq!(Screen::ask(&found(&apple_tv)), None);
}

/// The state of an Apple TV known by `identity`, kept in `folder`, its
/// answers as late as `network` says, by `clock`, each as late as a seed of 7
/// picks.
fn kept_as(
    identity: Identity,
    folder: Option<Folder>,
    network: Arc<Network>,
    clock: Clock,
) -> Kept {
    let (nudge, _) = futures::channel::mpsc::unbounded();
    let device = Device::AppleTv4k.airplay().unwrap();
    let owner = Emulated {
        device,
        folder,
        session: Shown::new(Session::default(), nudge),
        network,
        rate: RATE,
        clock,
        client: Client::default(),
        player: None,
        over: false,
        random: fastrand::Rng::with_seed(7),
    };
    let core = Core::new(device.receiver(SignIn::Pin), identity, "", owner);
    Kept(Mutex::new(core))
}

/// A sender forgotten while the one before is still being written out, as
/// that takes long, is gone from what's kept too: what's kept isn't the one
/// before, written after it.
#[test]
fn a_change_made_as_another_is_written_is_kept() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let paired = |id: usize| Paired {
        id: id.to_string(),
        key: [7; 32],
    };
    let identity = Identity {
        paired: (0..100_000).map(paired).collect(),
        ..Identity::new()
    };
    let network = Arc::new(Network::new(Speed::Unlimited));
    let clock = Clock::stepped(Instant::now());
    let kept = kept_as(identity, Some(folder.clone()), network, clock);
    std::thread::scope(|scope| {
        for id in ["7", "99999"] {
            let kept = &kept;
            scope.spawn(move || kept.with(|core| core.forget(id)));
        }
    });
    let now = kept.with(|core| core.identity());
    assert_eq!(now.paired.len(), 99_998);
    assert!(kept::airplay_identity(&folder) == now, "kept as it is");
}

/// Once it's let go of as it plays, it plays and shows nothing that a sender
/// still asks of it.
#[test]
fn let_go_of_it_plays_nothing_more() {
    let settings = settings(Device::AppleTv4k, SignIn::Pin);
    let (airplay, _session) = start(&settings, Identity::new(), None);
    let kept = Arc::clone(&airplay.kept);
    let play = |url: &str| {
        let told = Told::Play {
            url: url.into(),
            start: Start::Seconds(0.0),
            rate: 1.0,
        };
        kept.with(|core| {
            core.owner.heard(Heard::Told(told));
            let shown = core.owner.session.get();
            let playing = shown.playing().map(|item| item.url.clone());
            (core.owner.player.is_some(), playing)
        })
    };
    // Nothing's there to fetch it from.
    let url = "http://127.0.0.1:9/video.m3u8";
    assert_eq!(play(url), (true, Some(url.to_owned())));
    drop(airplay);
    assert!(kept.with(|core| core.owner.player.is_none()));
    let (plays, shown) = play("http://127.0.0.1:9/late.m3u8");
    assert!(!plays);
    assert_ne!(shown.as_deref(), Some("http://127.0.0.1:9/late.m3u8"));
}

/// Set to answer late, each answer waits as late as is picked for it, by
/// its clock; set to answer at once, it doesn't wait.
#[test]
fn set_to_answer_late_each_answer_waits_as_late_as_is_picked() {
    let clock = Clock::stepped(Instant::now());
    let network = Arc::new(Network::new(Speed::Unlimited));
    let kept = kept_as(Identity::new(), None, Arc::clone(&network), clock.clone());
    let kept = Arc::new(kept);
    let asked = Received {
        method: "GET".into(),
        uri: "/playback-info".into(),
        headers: Vec::new(),
        body: Vec::new(),
        sealed: false,
    };
    // At once, with the clock never stepped.
    assert_eq!(kept.deliver(&asked), Delivery::Whole);
    let late = Late::at(0.5);
    network.set_late(late);
    let mut random = fastrand::Rng::with_seed(7);
    let _at_once = late.pick(&mut random);
    let picked = late.pick(&mut random);
    assert!(picked > Duration::from_millis(1), "{picked:?}");
    let answering = std::thread::spawn({
        let kept = Arc::clone(&kept);
        move || kept.deliver(&asked)
    });
    clock.until_waiting(1);
    // Others reach its state meanwhile.
    assert_eq!(kept.with(|core| core.paired()), []);
    clock.step(picked - Duration::from_millis(1));
    assert_eq!(clock.waiting(), 1, "not yet");
    clock.step(Duration::from_millis(1));
    assert_eq!(answering.join().unwrap(), Delivery::Whole);
}

/// Dropped, it's off the network.
#[test]
fn dropped_it_takes_no_more_connections() {
    let (airplay, _) = start(
        &settings(Device::AppleTv4k, SignIn::Open),
        Identity::new(),
        None,
    );
    let found = found(&airplay);
    drop(airplay);
    assert!(VideoSession::connect(&found, None, &sender()).is_err());
}
