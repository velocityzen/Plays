use std::collections::HashMap;
use std::net::Ipv4Addr;

use airplay::{
    Credentials, Error, Features, Pairing, PasswordPairing, PinPairing, PlaybackState, Record,
    Screen, Sender, VideoSession,
};

use super::*;
use crate::testing::Scratch;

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
    let airplay = AirPlay::start(settings, identity, at, folder, Arc::clone(&session)).unwrap();
    (airplay, session)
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
    for device in Device::ALL {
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
    for device in Device::ALL {
        let (airplay, session) = start(&settings(device, SignIn::Open), Identity::new(), None);
        connect(&airplay, None).unwrap().stop();
        assert!(airplay.identity().paired.is_empty(), "{device:?}");
        assert_eq!(session.get().pin, None, "{device:?}");
    }
}

/// A sender casts: it shows who, what and from where, and says it's
/// loading, as it has no picture yet.
#[test]
fn a_sender_casts_and_it_waits_for_a_picture() {
    for device in [Device::AppleTv4k, Device::AppleTv3] {
        let (airplay, shown) = start(&settings(device, SignIn::Open), Identity::new(), None);
        let mut session = connect(&airplay, None).unwrap();
        let sender = shown.get().sender.unwrap_or_default();
        assert!(sender.starts_with("Plays test"), "{device:?}: {sender}");
        let url = "http://192.0.2.1:8080/stream/master.m3u8";
        session.play(url, 12.0, Some(60.0), true).unwrap();
        let told = shown.get();
        let playing = told.playing().expect("told to play");
        assert_eq!(playing.url, url, "{device:?}");
        let position = match playing.position {
            Start::Seconds(seconds) => seconds,
            Start::Share(share) => share * 60.0,
        };
        assert!((position - 12.0).abs() < 0.01, "{device:?}: {position}");
        let info = session.playback_info().unwrap();
        assert_eq!(info.state, PlaybackState::Loading, "{device:?}");
        session.stop();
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
