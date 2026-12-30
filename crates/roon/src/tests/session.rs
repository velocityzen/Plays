use network::events::{wait, wait_for};

use super::*;
use crate::fake::{FakeServer, Manners, OUTPUT, ZONE, zone};
use crate::tests::{on, song};

/// The first status of `track` doing `state`.
fn does(session: &mut Session, track: Track, state: State) -> Status {
    let found = wait_for(
        session,
        |event| matches!(event, Event::Status(now) if (now.track, now.state) == (track, state)),
    );
    match found {
        Some(Event::Status(status)) => status,
        other => panic!("{other:?} before {track} was {state:?}"),
    }
}

/// What the server says of a track, now.
fn answer(name: &str, last: bool) -> Answer {
    Answer {
        name: name.into(),
        body: json!({}),
        last,
        at: Instant::now(),
    }
}

/// Once `session` has heard all that the server said by now: what it says
/// next, it says after it answers this.
fn all_heard(session: &mut Session) {
    assert!(session.client.start_session("no such zone").is_err());
    session.catch_up();
}

/// Have `fake` play `url`, once it was given it.
fn playing(fake: &FakeServer, session: &mut Session) -> Track {
    let track = session.play(&song("http://here/1"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.report_playing();
    does(session, track, State::Playing);
    track
}

#[test]
fn the_server_is_told_what_it_plays_and_from_where() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let media = Media {
        cover: Some("http://here/cover".into()),
        ..song("http://here/1")
    };
    session.play(&media, 12.5).unwrap();
    assert_eq!(session.status().unwrap().position, 12.5);
    assert!(fake.wait_for(|state| state.playing.is_some()));
    let state = fake.state();
    let asked = &state.playing.as_ref().unwrap().body;
    assert_eq!(asked["media_url"], "http://here/1");
    assert_eq!(asked["seek_position_ms"], 12_500);
    assert_eq!(
        (&asked["slot"], &asked["type"]),
        (&"play".into(), &"track".into())
    );
    let info = &asked["info"];
    assert_eq!(info["one_line"]["line1"], "Song - Artist");
    assert_eq!(info["three_line"]["line3"], "Album");
    assert_eq!(info["image_url"], "http://here/cover");
}

#[test]
fn one_said_to_be_no_time_long_is_of_no_known_length() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    fake.state().length = 0;
    playing(&fake, &mut session);
    assert_eq!(session.status().unwrap().length, None);
}

#[test]
fn one_with_no_artist_is_called_its_title() {
    let info = Media {
        artist: None,
        album: None,
        ..song("http://here/1")
    }
    .info();
    assert_eq!(info["one_line"]["line1"], "Song");
    assert_eq!(info["two_line"]["line2"], "");
    assert_eq!(info.get("image_url"), None);
}

#[test]
fn it_says_what_the_track_does() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let track = playing(&fake, &mut session);
    let status = session.status().unwrap();
    assert_eq!((status.length, status.at), (Some(60.0), None));
    fake.report_position(3);
    let Some(Event::Status(at)) = wait(&mut session) else {
        panic!("it didn't say where it is");
    };
    assert_eq!(at.position, 3.0);
    assert!(at.at.is_some());
    fake.finish("EndedNaturally");
    let ended = does(&mut session, track, State::Ended);
    assert_eq!((ended.position, ended.at), (60.0, None));
}

#[test]
fn where_the_track_before_was_isnt_where_this_one_is() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    session.play(&song("http://here/1"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.report_position(42);
    fake.report_playing();
    let Some(Event::Status(first)) = wait(&mut session) else {
        panic!("it didn't play");
    };
    assert_eq!((first.state, first.position), (State::Playing, 0.0));
}

#[test]
fn it_pauses_and_plays_on() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let track = playing(&fake, &mut session);
    assert!(!session.resume().unwrap(), "it plays already");
    assert!(session.pause().unwrap());
    does(&mut session, track, State::Paused);
    assert!(!session.pause().unwrap(), "it's paused already");
    assert!(session.resume().unwrap());
    let on = does(&mut session, track, State::Playing);
    assert!(on.at.is_some());
    assert_eq!(on.length, Some(60.0), "said as it began");
    let state = fake.state();
    let asked: Vec<&Value> = state.asked("control");
    assert_eq!(asked.len(), 2);
    assert_eq!(
        (&asked[0]["control"], &asked[1]["control"]),
        (&"pause".into(), &"play".into())
    );
    assert_eq!(asked[0]["zone_or_output_id"], ZONE);
}

/// The zone plays Roon's own music then, or is about to stop doing so.
#[test]
fn whats_told_to_a_zone_isnt_while_our_track_doesnt_play_there() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let nothing_told = |session: &mut Session, when: &str| {
        assert!(!session.pause().unwrap(), "{when}");
        assert!(!session.resume().unwrap(), "{when}");
        assert!(!session.seek(5.0).unwrap(), "{when}");
        let state = fake.state();
        assert!(state.asked("control").is_empty(), "{when}");
        assert!(state.asked("seek").is_empty(), "{when}");
    };
    nothing_told(&mut session, "nothing given");
    let track = session.play(&song("http://here/1"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    nothing_told(&mut session, "loading");
    fake.report_playing();
    fake.finish("EndedNaturally");
    does(&mut session, track, State::Ended);
    nothing_told(&mut session, "ended");
    let track = session.play(&song("http://here/2"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.finish("MediaError");
    does(&mut session, track, State::Failed);
    nothing_told(&mut session, "failed");
}

#[test]
fn it_goes_to_a_whole_second() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    playing(&fake, &mut session);
    assert!(session.seek(30.9).unwrap());
    let status = session.status().unwrap();
    assert_eq!((status.position, status.at), (30.0, None));
    let state = fake.state();
    let asked = state.asked("seek")[0];
    assert_eq!(
        (&asked["how"], &asked["seconds"]),
        (&"absolute".into(), &30.into())
    );
}

#[test]
fn it_goes_on_to_the_next() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let first = playing(&fake, &mut session);
    let next = session.set_next(Some(&song("http://here/2"))).unwrap();
    assert!(fake.wait_for(|state| state.next.is_some()));
    assert_eq!(session.status().unwrap().track, first);
    fake.start_next();
    does(&mut session, next.unwrap(), State::Loading);
    does(&mut session, next.unwrap(), State::Playing);
    assert_eq!(fake.state().playing.as_ref().unwrap().url, "http://here/2");
}

#[test]
fn its_length_said_once_is_kept() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let track = playing(&fake, &mut session);
    session.kept.track(track, &answer("Unpaused", false));
    assert_eq!(session.status().unwrap().length, Some(60.0));
}

#[test]
fn a_next_it_doesnt_go_on_to_can_be_played_then() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let first = playing(&fake, &mut session);
    let media = song("http://here/2");
    session.set_next(Some(&media)).unwrap();
    assert!(fake.wait_for(|state| state.next.is_some()));
    fake.discard_next();
    does(&mut session, first, State::Ended);
    let again = session.play(&media, 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.report_playing();
    does(&mut session, again, State::Playing);
}

/// The next may be heard to play before the one before to end.
#[test]
fn it_goes_on_to_a_next_that_plays_already() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let first = playing(&fake, &mut session);
    let next = session.set_next(Some(&song("http://here/2"))).unwrap();
    let next = next.unwrap();
    session.kept.track(next, &answer("Playing", false));
    does(&mut session, next, State::Playing);
    session.kept.track(first, &answer("OnToNext", true));
    let now = session.status().unwrap();
    assert_eq!((now.track, now.state), (next, State::Playing));
}

#[test]
fn another_next_or_none_or_something_else_takes_the_place_of_the_next() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    playing(&fake, &mut session);
    let (second, third) = (song("http://here/2"), song("http://here/3"));
    session.set_next(Some(&second)).unwrap();
    assert!(fake.state().asked("clear").is_empty(), "nothing to clear");
    session.set_next(Some(&third)).unwrap();
    assert!(
        fake.wait_for(|state| { (state.next.as_ref()).is_some_and(|next| next.url == third.url) })
    );
    assert_eq!(fake.state().asked("clear")[0]["slots"], json!(["queue"]));
    assert_eq!(session.set_next(None).unwrap(), None);
    assert_eq!(fake.state().next, None);

    session.set_next(Some(&second)).unwrap();
    let played = session.play(&third, 0.0).unwrap();
    assert!(fake.wait_for(|state| {
        (state.playing.as_ref()).is_some_and(|playing| playing.url == third.url)
    }));
    assert_eq!(fake.state().next, None);
    fake.report_playing();
    does(&mut session, played, State::Playing);
}

#[test]
fn a_track_it_cant_play_fails_and_another_plays() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let track = session.play(&song("http://here/1"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.finish("MediaError");
    does(&mut session, track, State::Failed);
    playing(&fake, &mut session);
}

#[test]
fn a_next_it_cant_play_isnt_gone_on_to() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let first = playing(&fake, &mut session);
    fake.state().manners = Manners::Refuses;
    session.set_next(Some(&song("http://here/2"))).unwrap();
    assert!(
        session.set_muted(OUTPUT, true).is_err(),
        "answered after it"
    );
    fake.finish("OnToNext");
    does(&mut session, first, State::Ended);
}

#[test]
fn what_ends_the_session_there_ends_it_here() {
    for (track, name, why) in [
        (true, "StoppedUser", Ended::Stopped),
        (true, "Cleared", Ended::Stopped),
        (true, "ZoneLost", Ended::Gone),
        (true, "SessionNotFound", Ended::Gone),
        (false, "SessionEnded", Ended::Stopped),
        (false, "ZoneLost", Ended::Gone),
    ] {
        let fake = FakeServer::enabled();
        let mut session = on(&fake);
        playing(&fake, &mut session);
        if track {
            fake.finish(name);
        } else {
            fake.finish_session(name);
        }
        assert_eq!(wait(&mut session), Some(Event::Ended(why)), "{name}");
        assert_eq!(wait(&mut session), None, "{name}: nothing after it");
        let over = session.play(&song("http://here/2"), 0.0);
        assert!(matches!(over, Err(Error::Ended)), "{name}");
        assert!(matches!(session.pause(), Err(Error::Ended)), "{name}");
        // One the server didn't end is ended there too.
        session.stop();
        let ended = fake.state().asked("end_session").len();
        assert_eq!(ended, usize::from(track), "{name}");
    }
}

#[test]
fn the_volume_set_is_there_once_the_server_says_so() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    let volume = |session: &mut Session| {
        all_heard(session);
        session.outputs()[0].volume.unwrap()
    };
    let scale = volume(&mut session).scale.unwrap();
    session.set_volume(OUTPUT, scale.value_at(0.34)).unwrap();
    assert_eq!(volume(&mut session).scale.unwrap().value, 17.0);
    session.set_muted(OUTPUT, true).unwrap();
    assert!(volume(&mut session).muted);
    session.set_muted(OUTPUT, false).unwrap();
    assert!(!volume(&mut session).muted);
    let state = fake.state();
    let asked = state.asked("change_volume")[0];
    assert_eq!(
        *asked,
        json!({"output_id": OUTPUT, "how": "absolute", "value": 17})
    );
}

#[test]
fn a_volume_refused_stays_as_it_was() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    fake.state().manners = Manners::Refuses;
    let refused = session.set_volume(OUTPUT, 30.0);
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");
    assert!(session.set_muted(OUTPUT, true).is_err());
    let volume = session.outputs()[0].volume.unwrap();
    assert_eq!((volume.scale.unwrap().value, volume.muted), (20.0, false));
}

#[test]
fn stopping_or_letting_go_of_it_ends_the_session_there() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    playing(&fake, &mut session);
    session.stop();
    assert_eq!(fake.state().playing, None, "stopped by then");
    assert_eq!(fake.state().asked("end_session").len(), 1);

    drop(on(&fake));
    assert!(fake.wait_for(|state| state.asked("end_session").len() == 2));
}

/// It has no outputs while its zone is gone, as when the user groups them
/// another way, and other zones are none of its concern.
/// One that takes its place on the zone plays on as the one before is let go
/// of, which was told that it's over.
#[test]
fn a_session_ended_late_leaves_the_one_begun_since_as_it_is() {
    let fake = FakeServer::enabled();
    let mut before = on(&fake);
    playing(&fake, &mut before);
    let mut since = before.client.start_session(ZONE).unwrap();
    assert_eq!(
        wait_for(&mut before, |event| matches!(event, Event::Ended(_))),
        Some(Event::Ended(Ended::Stopped))
    );
    let track = playing(&fake, &mut since);
    let session = json!({"session_id": "fake-session-0"});
    let late = (since.client).request(END, session, "SessionEnded");
    assert!(late.is_err(), "it isn't on");
    drop(before);
    all_heard(&mut since);
    assert_eq!(since.status().map(|status| status.track), Some(track));
    assert!(fake.state().playing.is_some());
    assert_eq!(since.hear(), None, "it goes on");
}

#[test]
fn its_outputs_are_those_its_zone_has_now() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    all_heard(&mut session);
    let ids = |session: &Session| -> Vec<String> {
        let outputs = session.outputs().iter();
        outputs.map(|output| output.id.clone()).collect()
    };
    assert_eq!(ids(&session), [OUTPUT]);
    fake.set_zones(vec![zone("den", "Den", "another", 5.0)]);
    all_heard(&mut session);
    assert_eq!(ids(&session), [""; 0]);
    fake.set_zones(vec![zone(ZONE, "Living Room", "new", 5.0)]);
    all_heard(&mut session);
    assert_eq!(ids(&session), ["new"]);
}

/// Where the track is, said over and over while nothing asks, is kept as
/// it is now.
#[test]
fn a_session_not_heard_for_long_knows_where_the_track_is() {
    let fake = FakeServer::enabled();
    let mut session = on(&fake);
    playing(&fake, &mut session);
    let many = 2 * MAX_WAITING as u64;
    for second in 1..=many {
        fake.report_position(second);
    }
    all_heard(&mut session);
    let status = session.status().unwrap();
    assert_eq!(
        (status.position, status.state),
        (many as f64, State::Playing)
    );
    assert!(session.pause().unwrap(), "still on");
}

/// More than that isn't kept without end: the session is over, here and
/// there, while the others go on.
#[test]
fn a_session_told_too_much_while_it_isnt_heard_ends() {
    let fake = FakeServer::enabled();
    (fake.state().zones).push(zone("another-zone", "Kitchen", "another", 20.0));
    let mut session = on(&fake);
    let another = session.client.start_session("another-zone").unwrap();
    playing(&fake, &mut session);
    for _ in 0..MAX_WAITING {
        fake.say("Paused");
        fake.say("Playing");
    }
    assert!(session.client.start_session("no such zone").is_err());
    let ended = wait_for(&mut session, |event| matches!(event, Event::Ended(_)));
    assert_eq!(ended, Some(Event::Ended(Ended::Gone)));
    assert_eq!(wait(&mut session), None);
    drop(session);
    assert!(fake.wait_for(|state| state.asked("end_session").len() == 1));
    assert!(another.kept.on().is_ok());
}

/// Its events are news of what changed, of which the oldest go first, but
/// how it ended is always told.
#[test]
fn news_that_isnt_asked_for_doesnt_pile_up() {
    let mut kept = Kept::new("session".into());
    kept.go_on(1);
    for _ in 0..MAX_WAITING {
        kept.track(1, &answer("Playing", false));
        kept.track(1, &answer("Paused", false));
    }
    assert_eq!(kept.news.len(), MAX_WAITING);
    kept.track(1, &answer("StoppedUser", true));
    assert_eq!(kept.news.back(), Some(&Event::Ended(Ended::Stopped)));
}
