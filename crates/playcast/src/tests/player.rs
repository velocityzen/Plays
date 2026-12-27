use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use url::Url;

use super::*;
use crate::fetch::Client;
use crate::loader::{self, Playback};
use crate::speaker::RATE;
use crate::speed::Speed;
use crate::testing::{Answer, Cast, Sent, Served, ignored, playback};

/// A stream of 5 segments of 2 s, at `video.m3u8`.
fn stream() -> Served {
    let served = Served::start();
    let mut playlist = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n");
    for at in 0..5 {
        playlist.push_str(&format!("#EXTINF:2.000,\n{at}.ts\n"));
        served.answer(&format!("{at}.ts"), Answer::media(10_000));
    }
    playlist.push_str("#EXT-X-ENDLIST\n");
    served.answer("video.m3u8", Answer::playlist(&playlist));
    served
}

/// A player of `url` through `network`, at rate 1; what it shows comes
/// to the receiver, while `shown` says it's shown.
fn start(
    url: Url,
    network: &Network,
    shown: impl Fn() -> bool + Send + 'static,
) -> (Player, mpsc::Receiver<Playback>) {
    start_at(Clock::system(), url, network, shown)
}

/// As `start`, at `clock`'s time.
fn start_at(
    clock: Clock,
    url: Url,
    network: &Network,
    shown: impl Fn() -> bool + Send + 'static,
) -> (Player, mpsc::Receiver<Playback>) {
    let loader = Loader::new(
        Client::default(),
        url,
        loader::Start::Seconds(0.0),
        1.0,
        None,
        network.get(),
        clock.now(),
    );
    let (show, showing) = mpsc::channel();
    let player = Player::start(loader, network, clock, RATE, move |playback| {
        shown() && show.send(playback).is_ok()
    });
    (player, showing)
}

/// What it shows once `done` says so of it: none if it stops first.
fn until(showing: &mpsc::Receiver<Playback>, done: impl Fn(&Playback) -> bool) -> Option<Playback> {
    showing.iter().find(done)
}

/// It plays what it fetches, does what it's told, and shows each at once;
/// dropped, it stops.
#[test]
fn a_player_does_what_it_is_told_and_stops_once_dropped() {
    let served = stream();
    let network = Network::new(Speed::Unlimited);
    let (player, showing) = start(served.url("video.m3u8"), &network, || true);
    until(&showing, |playback| playback.to_end).expect("all of it loaded");
    player.set_rate(0.0);
    until(&showing, |playback| playback.playhead.rate == 0.0).expect("paused");
    player.seek(7.0);
    let sought = until(&showing, |playback| playback.playhead.position == 7.0).expect("sought");
    assert_eq!(sought.playhead.rate, 0.0, "still paused");
    network.set_cut(true);
    player.seek(3.0);
    until(&showing, |playback| playback.playhead.position == 3.0).expect("sought again");
    drop(player);
    // It stops, and lets go of what it shows to: what it showed ends.
    showing.iter().for_each(drop);
}

/// Says that its thread is there, and waits to be let go on.
type Hold = (mpsc::Sender<()>, mpsc::Receiver<()>);

/// What it's told goes by when it was told, though its thread is at
/// something else till the time has moved on.
#[test]
fn what_a_player_is_told_goes_by_when_it_was_told() {
    let served = stream();
    let network = Network::new(Speed::Unlimited);
    let clock = Clock::stepped(Instant::now());
    // Where its thread waits as it next shows what it does, once told so.
    let held: Arc<Mutex<Option<Hold>>> = Arc::default();
    let holds = Arc::clone(&held);
    let (player, showing) = start_at(
        clock.clone(),
        served.url("video.m3u8"),
        &network,
        move || {
            let hold = holds.lock().unwrap().take();
            if let Some((there, go)) = hold {
                there.send(()).unwrap();
                go.recv().unwrap();
            }
            true
        },
    );
    until(&showing, |playback| {
        playback.to_end && !playback.playhead.waiting
    })
    .expect("all of it loaded");
    let second = Duration::from_secs(1);
    let told = |rate: f64| {
        let ((there, comes), (go, waits)) = (mpsc::channel(), mpsc::channel());
        *held.lock().unwrap() = Some((there, waits));
        // Has it show what it does.
        network.set_cut(!network.get().cut);
        comes.recv().unwrap();
        player.set_rate(rate);
        clock.step(second);
        go.send(()).unwrap();
        let playback = until(&showing, |playback| playback.playhead.rate == rate);
        playback.expect("shown").position(clock.now())
    };
    assert_eq!(told(0.0), 0.0, "paused before the time moved on");
    assert_eq!(told(1.0), 1.0, "played before it did");
    assert_eq!(told(2.0), 3.0, "faster before it did");
    assert_eq!(told(0.0), 3.0, "paused again");
}

/// A player no longer shown stops, though it's not dropped.
#[test]
fn a_player_no_longer_shown_stops() {
    let served = stream();
    let network = Network::new(Speed::Unlimited);
    let shown = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let showing_it = Arc::clone(&shown);
    let (player, showing) = start(served.url("video.m3u8"), &network, move || {
        showing_it.load(std::sync::atomic::Ordering::SeqCst)
    });
    until(&showing, |playback| playback.to_end).expect("all of it loaded");
    shown.store(false, std::sync::atomic::Ordering::SeqCst);
    player.seek(4.0);
    assert!(until(&showing, |_| false).is_none(), "it stopped");
    drop(player);
}

/// The network it's told of is the one it fetches through: cut, nothing
/// comes till it's connected again.
#[test]
fn a_player_fetches_as_the_network_is_set() {
    let served = stream();
    let network = Network::new(Speed::Unlimited);
    network.set_cut(true);
    let (_player, showing) = start(served.url("video.m3u8"), &network, || true);
    let first = until(&showing, |_| true).expect("shown");
    assert!(first.loaded.all().is_empty());
    network.set_cut(false);
    until(&showing, |playback| playback.to_end).expect("all of it loaded");
}

/// What plays is decoded onto its screen, pictures and sound, from where
/// it starts and from where a seek goes: segments as the stream server
/// makes them, and a file fetched in ranges.
#[test]
fn what_plays_is_decoded_onto_its_screen() {
    let Some(path) = ignored("embeddedmov_textexcerpt.mp4") else {
        return;
    };
    // A frame of it, in seconds.
    let frame = 1001.0 / 24000.0;
    let cast = Cast::of(path.clone(), None);
    let served = Served::start();
    let film = Answer {
        body: Arc::new(std::fs::read(&path).unwrap()),
        ..Answer::media(0)
    };
    served.answer("film.mp4", film);
    for url in [cast.url.clone(), served.url("film.mp4")] {
        let network = Network::new(Speed::Unlimited);
        let (player, showing) = start(url.clone(), &network, || true);
        let screen = player.screen();
        assert!(screen.wait_held(0), "{url}");
        // How long it lasts, as its playlist or its decoder says.
        let known = until(&showing, |playback| playback.duration.is_some()).unwrap();
        let duration = known.duration.unwrap();
        assert!((duration - 27.4).abs() < 0.1, "{duration} of {url}");
        let first = screen.advance_to(0.0).unwrap();
        assert!(first.time.abs() < frame, "{} of {url}", first.time);
        player.seek(15.0);
        assert!(screen.wait_held(1), "{url}");
        let sought = screen.advance_to(15.0).unwrap();
        assert!(
            (sought.time - 15.0).abs() < frame,
            "{} of {url}",
            sought.time
        );
    }
}

/// What plays goes on with no window drawing it, as when it's covered:
/// its pictures are let go of, so it's decoded to its end, and its speaker
/// has its sound all along.
#[test]
fn what_plays_goes_on_with_nothing_drawing_it() {
    let served = Served::start();
    let film = Answer {
        body: Arc::new(std::fs::read(Sent::file()).unwrap()),
        ..Answer::media(0)
    };
    served.answer("clip.mp4", film);
    let clock = Clock::stepped(Instant::now());
    let network = Network::new(Speed::Unlimited);
    let loader = Loader::new(
        Client::default(),
        served.url("clip.mp4"),
        loader::Start::Seconds(0.0),
        1.0,
        None,
        network.get(),
        clock.now(),
    );
    let player = Player::start(loader, &network, clock.clone(), RATE, |_| true);
    let screen = player.screen();
    assert!(screen.wait_held(0));
    // Of its 2 s, it holds 1.2 s of pictures.
    let step = Duration::from_millis(50);
    let mut heard = vec![0.0; RATE as usize / 20 * 2];
    let mut position = 0.0;
    for _ in 0..1_000 {
        clock.step(step);
        clock.until_waiting(1);
        position = screen.clock(clock.now());
        if position >= 1.9 {
            break;
        }
        let to = position + step.as_secs_f64();
        assert!(screen.wait_decoded_to(to), "stuck short of {to} s");
        screen.fill(&mut heard, RATE, 0.0, clock.now());
        let silent = heard.iter().all(|&sample| sample == 0.0);
        assert!(!silent || position == 0.0, "silent at {position} s");
    }
    assert!(position >= 1.9, "it stays at {position} s");
}

/// What gets to its end is shown at once, though nothing else changed and
/// it was shown a moment before.
#[test]
fn what_gets_to_its_end_is_shown_at_once() {
    let now = Instant::now();
    let url = Url::parse("http://192.0.2.1/video.m3u8").unwrap();
    let set = crate::speed::Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let start = loader::Start::Seconds(3.9);
    let mut playback = Loader::new(Client::default(), url, start, 1.0, None, set, now).playback();
    playback.duration = Some(4.0);
    playback.to_end = true;
    playback.playhead.waiting = false;
    let shown = (playback.clone(), now);
    let soon = now + Duration::from_millis(50);
    assert!(!worth_showing(Some(&shown), &playback, soon));
    let at_end = now + Duration::from_millis(100);
    assert!(playback.ended(at_end));
    assert!(worth_showing(Some(&shown), &playback, at_end));
    let ended = (playback.clone(), at_end);
    let later = at_end + Duration::from_millis(100);
    assert!(!worth_showing(Some(&ended), &playback, later), "shown once");
}

/// A player shows what it does while it's the last started, and says so
/// each time: one that's replaced, or stopped, shows nothing more, and is
/// told so.
#[test]
fn a_player_no_longer_the_last_shows_nothing() {
    let (nudge, _) = futures::channel::mpsc::unbounded();
    let session = Shown::new(Session::default(), nudge);
    session.change(|session| session.players = 1);
    let (told, tells) = mpsc::channel();
    let seen = Arc::clone(&session);
    let mut show = shows(Arc::clone(&session), 1, move || {
        told.send(seen.get().playback).unwrap();
    });
    let shown = playback(10.0, 0.0, 1.0, Instant::now());
    assert!(show(shown.clone()));
    assert_eq!(session.get().playback, Some(shown.clone()));
    assert_eq!(tells.try_recv(), Ok(Some(shown.clone())), "once it's shown");
    session.change(|session| {
        session.players = 2;
        session.playback = None;
    });
    assert!(!show(shown));
    assert_eq!(session.get().playback, None);
    assert!(tells.try_recv().is_err());
}
