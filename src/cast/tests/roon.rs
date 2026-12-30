use std::time::Instant;

use ::roon::fake::{FakeServer, Manners, OUTPUT, TOKEN, ZONE, zone};
use media::Tags;
use serde_json::Value;

use super::*;
use crate::cast::target::Cover;
use crate::files::Folder;
use crate::testing;

/// Servers kept nowhere but here.
fn servers() -> Arc<RoonServers> {
    Arc::new(RoonServers::load(&Folder::default(), None))
}

/// A target that has found `fake`, its time standing still.
fn target_with(fake: &FakeServer, servers: &Arc<RoonServers>) -> RoonTarget {
    let clock = Clock::stepped(Instant::now());
    RoonTarget::start_at(fake.queried_at(), Arc::clone(servers), clock)
}

/// A target let in by `fake` before, that knows its zones.
fn let_in(fake: &FakeServer) -> RoonTarget {
    let servers = servers();
    servers.keep(&fake.server().id, "Fake Server", TOKEN);
    let target = target_with(fake, &servers);
    testing::until(|| target.is_let_in());
    target
}

/// Once `target` offers `wanted`, and nothing else.
fn offers(target: &RoonTarget, wanted: &[&str]) {
    testing::until(|| names(target) == wanted);
}

/// Once `fake` was asked for its zones `times` times.
fn subscribed(fake: &FakeServer, times: usize) {
    assert!(fake.wait_for(|state| state.asked("subscribe_zones").len() >= times));
}

fn names(target: &RoonTarget) -> Vec<String> {
    let devices = target.devices().into_iter();
    devices.map(|device| device.name).collect()
}

/// A session on the fake's zone.
fn session_on(target: &RoonTarget) -> Box<dyn Session> {
    let devices = target.devices();
    let zone = devices.iter().find(|device| device.id == ZONE);
    target.connect(zone.expect("the fake's zone")).unwrap()
}

/// A song of a minute.
fn song(name: &str) -> Load {
    Load {
        url: format!("http://192.0.2.1:8080/cast/{name}"),
        certificate: None,
        mime: "audio/flac".into(),
        protocol_info: String::new(),
        tags: Tags {
            title: Some("America".into()),
            artist: Some("Simon & Garfunkel".into()),
            album: Some("Bookends".into()),
            ..Tags::default()
        },
        cover: None,
        sound: true,
        duration: Some(60.0),
        live: false,
        segments: None,
        file: true,
        start: 0.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: false,
        played: None,
        cast_id: String::new(),
    }
}

/// What `session` says once it has heard all the server said.
fn status(target: &RoonTarget, session: &mut dyn Session) -> Status {
    target.catch_up();
    session.status().expect("a status")
}

/// How `session` ended, waited for.
fn over(session: &mut dyn Session) -> Error {
    loop {
        let seen = crate::testing::changes();
        match session.status() {
            Err(err) => return err,
            Ok(_) => crate::testing::wait_for_change(seen),
        }
    }
}

/// The server plays what it was given last, and is at `position`.
fn plays_at(fake: &FakeServer, target: &RoonTarget, position: u64) {
    target.catch_up();
    fake.report_playing();
    fake.report_position(position);
}

/// `field` of each `name` the server was asked, once it was asked so many times.
fn asked<const N: usize>(fake: &FakeServer, name: &str, field: &str) -> [Value; N] {
    assert!(fake.wait_for(|state| state.asked(name).len() >= N));
    let state = fake.state();
    let asked = state.asked(name).into_iter();
    let asked: Vec<Value> = asked.map(|body| body[field].clone()).collect();
    asked.try_into().expect("asked no more often")
}

/// What a server offers changes with nothing asking for it: the bell rings
/// as it lets Plays in, as its zones change, and as it's lost.
#[test]
fn the_bell_rings_as_what_a_server_offers_changes() {
    let fake = FakeServer::start();
    let (bell, mut rung) = Bell::new();
    let clock = Clock::stepped(Instant::now());
    let target = RoonTarget::ringing_at(fake.queried_at(), servers(), clock, bell);
    let mut offers = |wanted: &[&str]| {
        while names(&target) != wanted {
            assert!(network::events::wait(&mut rung).is_some());
        }
    };
    offers(&["Fake Server"]);
    let refused = target.connect(&target.devices()[0]).err();
    assert_eq!(refused, Some(Error::NotEnabled));
    fake.enable();
    offers(&["Living Room"]);
    fake.set_zones(vec![zone("den", "Den", OUTPUT, 5.0)]);
    offers(&["Den"]);
    fake.drop_connection();
    offers(&[]);
}

#[test]
fn a_server_is_a_device_till_plays_is_enabled_there_then_its_zones_are() {
    let fake = FakeServer::start();
    let servers = servers();
    let target = target_with(&fake, &servers);
    let devices = target.devices();
    assert_eq!(names(&target), ["Fake Server"]);
    assert_eq!(devices[0].shows, Shows::Music);
    target.clients.take(Found::Changed(fake.server()));
    assert!(target.clients.known().is_empty(), "not till it's picked");

    let refused = target.connect(&devices[0]).err();
    assert_eq!(refused, Some(Error::NotEnabled));
    assert_eq!(names(&target), ["Fake Server"], "still to be enabled");
    assert_eq!(asked(&fake, "register", "display_name"), ["Plays"]);
    assert_eq!(asked(&fake, "register", "email"), [""]);

    fake.enable();
    offers(&target, &["Living Room"]);
    let id = &fake.server().id;
    assert_eq!(servers.token(id).as_deref(), Some(TOKEN));
}

/// One that's no longer let in, as when the user takes Plays out of Roon's
/// settings, is to be asked again.
#[test]
fn a_server_that_lets_plays_in_no_more_is_a_device_again() {
    let fake = FakeServer::start();
    let servers = servers();
    servers.keep(&fake.server().id, "Fake Server", "a token it gave up on");
    let target = target_with(&fake, &servers);
    offers(&target, &["Fake Server"]);
    let refused = target.connect(&target.devices()[0]).err();
    assert_eq!(refused, Some(Error::NotEnabled));
    fake.enable();
    offers(&target, &["Living Room"]);
}

#[test]
fn a_server_enabled_before_is_connected_to_as_its_found() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    assert_eq!(asked(&fake, "register", "token"), [TOKEN]);
    assert_eq!(names(&target), ["Living Room"]);
    fake.set_zones(vec![
        zone("attic", "Attic", "o1", 10.0),
        zone("den", "Den", "o2", 10.0),
    ]);
    offers(&target, &["Attic", "Den"]);
}

#[test]
fn a_server_forgotten_is_to_be_enabled_again() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    target.clients.servers.forget(&fake.server().id);
    assert_eq!(names(&target), ["Fake Server"]);
    assert!(fake.wait_for(|state| state.ended == 1), "it's let go of");
}

/// One that only didn't answer a search in time plays on; one that's lost
/// as well is gone.
#[test]
fn a_server_not_found_any_more_stays_while_its_connected() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    target.clients.take(Found::Removed(fake.server()));
    assert_eq!(names(&target), ["Living Room"]);
    let mut session = session_on(&target);
    fake.drop_connection();
    assert_eq!(over(&mut *session), Error::Gone);
    // Nor is it to be enabled.
    offers(&target, &[]);
    target.clients.take(Found::Removed(fake.server()));
    assert!(target.clients.known().is_empty());
}

#[test]
fn a_server_that_moves_is_connected_to_where_it_is() {
    let (before, now) = (FakeServer::start(), FakeServer::start());
    let target = let_in(&before);
    let moved = Server {
        address: now.server().address,
        ..before.server()
    };
    target.clients.take(Found::Changed(moved.clone()));
    subscribed(&now, 1);
    assert!(before.wait_for(|state| state.ended == 1), "let go of there");
    target.clients.take(Found::Changed(moved));
    offers(&target, &["Living Room"]);
    assert_eq!(now.state().asked("register").len(), 1, "once");
}

#[test]
fn a_zone_or_a_server_thats_gone_isnt_cast_to() {
    let mut fake = FakeServer::start();
    let target = let_in(&fake);
    let device = target.devices().remove(0);
    fake.set_zones(Vec::new());
    offers(&target, &[]);
    assert_eq!(target.connect(&device).err(), Some(Error::Gone));
    fake.go_away();
    fake.drop_connection();
    assert!(fake.wait_for(|state| state.ended == 1));
    assert_eq!(target.connect(&device).err(), Some(Error::Gone));
}

#[test]
fn a_song_is_given_with_whose_it_is_and_its_cover() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    let load = Load {
        cover: Some(Cover {
            url: "http://192.0.2.1:1/cover.png".into(),
            certificate: None,
            png: true,
            size: None,
        }),
        start: 12.5,
        ..song("one.flac")
    };
    session.load(&load).unwrap();
    let state = status(&target, &mut *session);
    assert_eq!(
        (state.state, state.position),
        (State::Buffering, Seconds(12.5))
    );
    assert_eq!(asked(&fake, "play", "media_url"), [load.url]);
    assert_eq!(asked(&fake, "play", "seek_position_ms"), [12_500]);
    let [info] = asked(&fake, "play", "info");
    assert_eq!(info["three_line"]["line1"], "America");
    assert_eq!(info["three_line"]["line2"], "Simon & Garfunkel");
    assert_eq!(info["three_line"]["line3"], "Bookends");
    assert_eq!(info["image_url"], "http://192.0.2.1:1/cover.png");

    fake.report_playing();
    let state = status(&target, &mut *session);
    assert_eq!(state.state, State::Buffering, "it's yet to say from where");
    plays_at(&fake, &target, 13);
    let state = status(&target, &mut *session);
    assert_eq!(
        (state.state, state.position),
        (State::Playing, Seconds(13.0))
    );
    assert_eq!(state.duration, Some(Seconds(60.0)));
    fake.finish("EndedNaturally");
    let state = status(&target, &mut *session);
    assert_eq!((state.state, state.position), (State::Ended, Seconds(60.0)));
}

/// It plays what it's given at once, so one that's to wait isn't given to
/// it till it's to play, and then from where it was left.
#[test]
fn a_song_loaded_paused_is_given_only_once_its_played() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    let load = Load {
        autoplay: false,
        start: 5.0,
        ..song("one.flac")
    };
    session.load(&load).unwrap();
    let state = status(&target, &mut *session);
    assert_eq!((state.state, state.position), (State::Paused, Seconds(5.0)));
    assert_eq!(state.duration, Some(Seconds(60.0)));
    session.seek(Seconds(20.0)).unwrap();
    session.pause().unwrap();
    let state = status(&target, &mut *session);
    assert_eq!(
        (state.state, state.position),
        (State::Paused, Seconds(20.0))
    );
    assert!(fake.state().asked("play").is_empty());
    session.play().unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    assert_eq!(asked(&fake, "play", "seek_position_ms"), [20_000]);
    // Another such, in place of one that plays, has that pause.
    plays_at(&fake, &target, 20);
    target.catch_up();
    session.load(&load).unwrap();
    assert_eq!(asked(&fake, "control", "control"), ["pause"]);
}

#[test]
fn it_is_paused_sought_and_played_on() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    plays_at(&fake, &target, 1);
    target.catch_up();
    session.pause().unwrap();
    assert_eq!(status(&target, &mut *session).state, State::Paused);
    session.play().unwrap();
    assert_ne!(status(&target, &mut *session).state, State::Paused);
    session.seek(Seconds(30.0)).unwrap();
    assert_eq!(asked(&fake, "control", "control"), ["pause", "play"]);
    assert_eq!(asked(&fake, "seek", "seconds"), [30]);
    assert_eq!(fake.state().asked("play").len(), 1, "given once");
}

/// Roon can't pause, nor seek in, what hasn't begun to play.
#[test]
fn paused_or_sought_as_it_loads_it_does_so_once_it_plays() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    session.pause().unwrap();
    session.seek(Seconds(30.0)).unwrap();
    assert_eq!(
        asked(&fake, "play", "seek_position_ms"),
        [Value::Null, 30_000.into()]
    );
    plays_at(&fake, &target, 30);
    status(&target, &mut *session);
    assert_eq!(asked(&fake, "control", "control"), ["pause"]);
    assert_eq!(status(&target, &mut *session).state, State::Paused);
    // Told to play before it could be paused, it plays on.
    session.load(&song("two.flac")).unwrap();
    session.pause().unwrap();
    session.play().unwrap();
    plays_at(&fake, &target, 0);
    assert_eq!(status(&target, &mut *session).state, State::Playing);
    assert_eq!(asked(&fake, "control", "control"), ["pause"], "no more");
}

#[test]
fn played_to_its_end_its_given_again_to_play() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    plays_at(&fake, &target, 59);
    fake.finish("EndedNaturally");
    target.catch_up();
    session.play().unwrap();
    plays_at(&fake, &target, 59);
    fake.finish("EndedNaturally");
    target.catch_up();
    session.seek(Seconds(40.0)).unwrap();
    assert_eq!(status(&target, &mut *session).state, State::Paused);
    session.play().unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    assert_eq!(
        asked(&fake, "play", "seek_position_ms"),
        [Value::Null, Value::Null, 40_000.into()]
    );
}

#[test]
fn it_goes_on_to_whats_next_which_is_said_once() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    session.set_next(Some(&song("two.flac"))).unwrap();
    assert!(fake.state().next.is_none(), "not till the first plays");
    plays_at(&fake, &target, 0);
    status(&target, &mut *session);
    status(&target, &mut *session);
    let [_, next] = asked(&fake, "play", "slot");
    assert_eq!(next, "queue", "given once");
    assert!(!session.take_went_on());
    fake.start_next();
    target.catch_up();
    assert!(session.take_went_on());
    assert!(!session.take_went_on());
    // It's the second from here on.
    fake.finish("EndedNaturally");
    target.catch_up();
    session.play().unwrap();
    let [_, _, again] = asked(&fake, "play", "media_url");
    assert!(again.as_str().unwrap().ends_with("two.flac"), "{again}");
}

/// Given another song to play now, it has nothing next, till it plays that.
#[test]
fn whats_next_is_given_again_after_another_song() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    session.set_next(Some(&song("two.flac"))).unwrap();
    plays_at(&fake, &target, 0);
    status(&target, &mut *session);
    target.catch_up();
    fake.start_next();
    target.catch_up();
    session.set_next(Some(&song("four.flac"))).unwrap();
    status(&target, &mut *session);
    session.load(&song("three.flac")).unwrap();
    assert!(!session.take_went_on(), "that's over");
    plays_at(&fake, &target, 0);
    status(&target, &mut *session);
    let slots: [Value; 5] = asked(&fake, "play", "slot");
    assert_eq!(slots, ["play", "queue", "queue", "play", "queue"]);
}

#[test]
fn whats_next_is_changed_or_let_go_of() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    plays_at(&fake, &target, 0);
    session.set_next(Some(&song("two.flac"))).unwrap();
    status(&target, &mut *session);
    session.set_next(Some(&song("three.flac"))).unwrap();
    status(&target, &mut *session);
    target.catch_up();
    let next = fake.state().next.clone().expect("the third");
    assert!(next.url.ends_with("three.flac"), "{}", next.url);
    session.set_next(None).unwrap();
    target.catch_up();
    assert!(fake.state().next.is_none());
}

/// A file it refuses is to go as a WAV, and what's played after it as the
/// file it is again; a WAV it refuses as well isn't played.
#[test]
fn a_file_roon_refuses_is_to_go_as_a_wav() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    assert!(session.profile().sends_as_is, "first of all");
    let refused = |session: &mut dyn Session, load: &Load, paused: bool| {
        session.load(load).unwrap();
        assert!(session.profile().sends_as_is, "what's next");
        assert!(fake.wait_for(|state| state.playing.is_some()));
        if paused {
            session.pause().unwrap();
        }
        fake.finish("MediaError");
        target.catch_up();
        session.status().err()
    };
    let file = Load {
        start: 12.0,
        ..song("one.oga")
    };
    let made = Load {
        file: false,
        ..song("sound.wav")
    };
    for paused in [false, true] {
        let again = Error::FileRefused {
            from: 12.0,
            playing: !paused,
        };
        assert_eq!(refused(&mut *session, &file, paused), Some(again));
        let profile = session.profile();
        assert!(!profile.sends_as_is);
        assert_eq!(profile.sound_stream, [Container::Wav]);
        let over = refused(&mut *session, &made, paused);
        assert_eq!(over, Some(Error::Unplayable));
    }
}

#[test]
fn a_session_that_ends_there_is_said_to() {
    let fake = FakeServer::start();
    let target = let_in(&fake);

    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    fake.finish_session("SessionEnded");
    target.catch_up();
    assert_eq!(session.status().err(), Some(Error::Stopped));

    let mut session = session_on(&target);
    fake.drop_connection();
    assert_eq!(over(&mut *session), Error::Gone);
}

/// The block's volume scales the output's own, and never past the most
/// Roon lets it go to.
#[test]
fn the_blocks_volume_scales_the_outputs() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    let load = Load {
        volume: 0.5,
        ..song("one.flac")
    };
    session.load(&load).unwrap();
    session.set_volume(0.51, false).unwrap();
    assert!(fake.state().asked("change_volume").is_empty(), "left as is");
    session.set_volume(1.0, false).unwrap();
    session.set_volume(0.25, true).unwrap();
    target.catch_up();
    session.set_volume(0.25, false).unwrap();
    let set: [Value; 2] = asked(&fake, "change_volume", "value");
    assert_eq!(set, [40, 10], "from 20 of the 50 it goes to");
    assert_eq!(asked(&fake, "mute", "how"), ["mute", "unmute"]);
    assert_eq!(asked(&fake, "mute", "output_id"), [OUTPUT, OUTPUT]);

    // Turned in Roon meanwhile.
    fake.set_zones(vec![zone(ZONE, "Living Room", OUTPUT, 8.0)]);
    target.catch_up();
    session.set_volume(0.5, false).unwrap();
    let [_, _, last] = asked(&fake, "change_volume", "value");
    assert_eq!(last, 16, "twice that");

    // Another plays along from now on, as loud as it was.
    session.set_volume(0.25, false).unwrap();
    fake.set_zones(vec![zone(ZONE, "Living Room", "another", 10.0)]);
    target.catch_up();
    session.set_volume(1.0, false).unwrap();
    let [.., last]: [Value; 5] = asked(&fake, "change_volume", "value");
    assert_eq!(last, 40, "its 10 were a quarter");
}

#[test]
fn a_muted_block_mutes_the_output() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    let muted = Load {
        muted: true,
        ..song("one.flac")
    };
    session.load(&muted).unwrap();
    assert_eq!(asked(&fake, "mute", "how"), ["mute"]);
}

#[test]
fn a_server_that_refuses_says_so() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let device = target.devices().remove(0);
    fake.state().manners = Manners::Refuses;
    let refused = target.connect(&device).err();
    assert!(matches!(refused, Some(Error::Failed(_))), "{refused:?}");
}

#[test]
fn stopped_it_ends_the_session_there() {
    let fake = FakeServer::start();
    let target = let_in(&fake);
    let mut session = session_on(&target);
    session.load(&song("one.flac")).unwrap();
    session.stop().unwrap();
    assert_eq!(fake.state().playing, None);
    assert_eq!(fake.state().asked("end_session").len(), 1);
}
