//! Casts to the fake device: connecting and launching, the heartbeat,
//! LOAD and the commands after it, status, and every way a cast ends.

use std::time::Instant;

use network::clock::Clock;
use network::events::{Receiver, wait, wait_for};
use serde_json::{Value, json};

use crate::fake::{FakeDevice, Kind, State};
use crate::proto::{CONNECTION, HEARTBEAT, MEDIA, PLATFORM, RECEIVER};
use crate::session::{HEARTBEAT_EVERY, SILENCE};
use crate::*;

/// How the cast ended, waited for as long as it takes: `None` if its
/// events end without saying, as when it's stopped or let go of here.
pub(crate) fn ended(events: &mut Receiver<Event>) -> Option<Ended> {
    match wait_for(events, |event| matches!(event, Event::Ended(_))) {
        Some(Event::Ended(why)) => Some(why),
        _ => None,
    }
}

/// The events waiting, read, none waited for.
fn waiting(events: &mut Receiver<Event>) -> Vec<Event> {
    let mut read = Vec::new();
    while let Ok(event) = events.try_recv() {
        read.push(event);
    }
    read
}

pub(crate) fn film() -> Media {
    Media {
        url: "http://192.0.2.1:8080/cast/master.m3u8".into(),
        content_type: "application/x-mpegURL".into(),
        stream_type: StreamType::Buffered,
        title: Some("A Film".into()),
        song: None,
        cover: None,
        duration: Some(5400.0),
        text_tracks: vec![TextTrack {
            id: 1,
            url: "http://192.0.2.1:8080/cast/subtitles.vtt".into(),
            content_type: "text/vtt".into(),
            name: "English".into(),
            language: Some("en".into()),
        }],
        hls_segments: Some(HlsSegments::Ts),
    }
}

/// Whether the cast has ended, by the events waiting, none waited for.
fn has_ended(events: &mut Receiver<Event>) -> bool {
    waiting(events)
        .iter()
        .any(|event| matches!(event, Event::Ended(_)))
}

/// The pings the device has had.
fn pings(state: &State) -> usize {
    state.received(HEARTBEAT, "PING").len()
}

/// How many heartbeats there are to the silence a cast ends after.
fn beats_to_silence() -> usize {
    usize::try_from(SILENCE.as_secs() / HEARTBEAT_EVERY.as_secs()).unwrap()
}

/// A session to a fake TV with the film loaded, its heartbeat timed by
/// `clock`.
pub(crate) fn casting_by(clock: Clock) -> (FakeDevice, Session, Receiver<Event>) {
    let fake = FakeDevice::start(Kind::Tv);
    let (session, events) = Session::connect_with_clock(&fake.device(), None, clock).unwrap();
    session.load(&film(), &Load::default()).unwrap();
    (fake, session, events)
}

/// A session to a fake TV with the film loaded, on a clock that isn't
/// stepped: no heartbeat, nor silence, however long the test takes.
pub(crate) fn casting() -> (FakeDevice, Session, Receiver<Event>) {
    casting_by(Clock::stepped(Instant::now()))
}

/// Connected, it pings the device each time the heartbeat comes round by
/// its clock, and the device answering keeps the cast well past the
/// silence a cast ends after.
#[test]
fn connecting_launches_the_default_media_receiver_and_keeps_the_heartbeat() {
    let fake = FakeDevice::start(Kind::Tv);
    let clock = Clock::stepped(Instant::now());
    let (session, mut events) =
        Session::connect_with_clock(&fake.device(), None, clock.clone()).unwrap();
    // CONNECT has no answer to wait for.
    assert!(fake.wait_for(|state| state.received(CONNECTION, "CONNECT").len() == 2));
    {
        let state = fake.state();
        let app = state.app.clone().expect("the app launched");
        let launch = state.received(RECEIVER, "LAUNCH");
        assert_eq!(launch[0].payload["appId"], "CC1AD845");
        let connects = state.received(CONNECTION, "CONNECT");
        let to: Vec<&str> = connects.iter().map(|c| c.destination.as_str()).collect();
        assert_eq!(to, [PLATFORM, app.transport.as_str()]);
        assert_eq!(pings(&state), 0, "none before the heartbeat comes round");
    }
    assert!(
        fake.wait_for(|state| state.pongs == 1),
        "it answers the device's ping"
    );
    for beat in 1..=2 * beats_to_silence() {
        clock.step(HEARTBEAT_EVERY);
        assert!(fake.wait_for(|state| pings(state) >= beat || state.ended > 0));
        assert_eq!(pings(&fake.state()), beat, "pinged once each time");
        // Answered after the device's PONG, so that's read by then; an
        // error once the cast has ended.
        assert_eq!(session.status().unwrap(), None, "nothing loaded yet");
    }
    assert!(!has_ended(&mut events));
    assert_eq!(
        session.volume(),
        Some(Volume {
            level: 0.5,
            muted: false
        })
    );
}

#[test]
fn load_carries_the_url_where_to_start_and_the_styled_subtitles() {
    let fake = FakeDevice::start(Kind::Tv);
    let (session, mut events) = Session::connect(&fake.device(), None).unwrap();
    let style = TextTrackStyle {
        font_scale: 1.5,
        background: Color([0, 0, 0, 0x80]),
        edge: Edge::DropShadow,
        ..TextTrackStyle::default()
    };
    let status = session
        .load(
            &film(),
            &Load {
                start: 42.5,
                autoplay: true,
                active_tracks: vec![1],
                style: Some(style),
            },
        )
        .unwrap();
    assert_eq!(status.state, PlayerState::Playing);
    assert_eq!(status.position, 42.5);
    assert_eq!(status.duration, Some(5400.0));
    assert_eq!(status.active_tracks, [1]);

    let state = fake.state();
    let load = &state.received(MEDIA, "LOAD")[0].payload;
    assert_eq!(load["media"]["contentId"], film().url);
    assert_eq!(load["media"]["contentType"], "application/x-mpegURL");
    assert_eq!(load["currentTime"], 42.5);
    assert_eq!(load["activeTrackIds"], serde_json::json!([1]));
    let track = &load["media"]["tracks"][0];
    assert_eq!(
        track["trackContentId"],
        "http://192.0.2.1:8080/cast/subtitles.vtt"
    );
    assert_eq!(track["trackContentType"], "text/vtt");
    let style = state.playing.as_ref().unwrap().style.clone().unwrap();
    assert_eq!(style["fontScale"], 1.5);
    assert_eq!(style["backgroundColor"], "#00000080");
    assert_eq!(style["edgeType"], "DROP_SHADOW");
    drop(state);
    assert!(
        wait_for(&mut events, |event| {
            matches!(event, Event::Media(status) if status.position == 42.5)
        })
        .is_some(),
        "its status comes as an event too"
    );
}

#[test]
fn play_pause_seek_subtitles_and_volume_reach_it() {
    let (fake, session, _events) = casting();
    assert_eq!(session.pause().unwrap().state, PlayerState::Paused);
    assert_eq!(session.play().unwrap().state, PlayerState::Playing);
    assert_eq!(session.seek(1234.0).unwrap().position, 1234.0);
    let style = TextTrackStyle {
        bold: true,
        ..TextTrackStyle::default()
    };
    assert_eq!(
        session
            .set_tracks(&[1], Some(&style))
            .unwrap()
            .active_tracks,
        [1]
    );
    assert!(
        session
            .set_tracks(&[], None)
            .unwrap()
            .active_tracks
            .is_empty()
    );
    assert_eq!(
        session.set_volume(0.25).unwrap(),
        Volume {
            level: 0.25,
            muted: false
        }
    );
    assert!(session.set_muted(true).unwrap().muted);
    assert_eq!(
        session.volume(),
        Some(Volume {
            level: 0.25,
            muted: true
        })
    );
    session.set_stream_volume(0.4, false).unwrap();

    let state = fake.state();
    let playing = state.playing.as_ref().unwrap();
    assert_eq!(playing.position, 1234.0);
    assert_eq!(
        (playing.volume, playing.muted),
        (0.4f32.into(), false),
        "what it plays has a volume of its own"
    );
    assert_eq!(state.volume, 0.25, "the device's stays");
    let stream = &state.received(MEDIA, "SET_VOLUME")[0];
    assert_eq!(stream.payload["mediaSessionId"], playing.media_session);
    assert_eq!(playing.style.as_ref().unwrap()["fontStyle"], "BOLD");
    assert!(state.muted);
    let pause = &state.received(MEDIA, "PAUSE")[0];
    assert_eq!(pause.payload["mediaSessionId"], playing.media_session);
    assert_eq!(pause.destination, state.app.as_ref().unwrap().transport);
}

#[test]
fn what_the_device_says_comes_as_events() {
    let (fake, session, mut events) = casting();
    fake.finish();
    let finished = wait_for(
        &mut events,
        |event| matches!(event, Event::Media(status) if status.state == PlayerState::Idle(Some(IdleReason::Finished))),
    );
    let Some(Event::Media(status)) = finished else {
        panic!("the end comes as an event")
    };
    assert_eq!(status.position, 5400.0);
    session.set_volume(0.75).unwrap();
    assert!(
        wait_for(&mut events, |event| {
            *event
                == Event::Volume(Volume {
                    level: 0.75,
                    muted: false,
                })
        })
        .is_some()
    );
}

#[test]
fn what_a_message_says_is_one_event_of_its_last_status_once() {
    let (fake, _session, mut events) = casting();
    let ours = fake.state().playing.as_ref().unwrap().media_session;
    let status = |at: usize, state: &str| json!({"mediaSessionId": ours, "playerState": state, "currentTime": at});
    let message =
        |statuses: Vec<Value>| json!({"type": "MEDIA_STATUS", "requestId": 0, "status": statuses});
    // Messages of as many statuses as 64 KB holds, as a device may send
    // while a request waits, and the same again.
    let many = message((1..=900).map(|at| status(at, "PLAYING")).collect());
    for _ in 0..3 {
        fake.say(MEDIA, &many);
    }
    fake.say(MEDIA, &message(vec![status(901, "PAUSED")]));
    let mut heard = Vec::new();
    let paused = wait_for(&mut events, |event| {
        let Event::Media(status) = event else {
            return false;
        };
        // What it was loaded at, before, is no matter here.
        if status.position > 0.0 {
            heard.push((status.state, status.position));
        }
        status.state == PlayerState::Paused
    });
    assert!(paused.is_some());
    assert_eq!(
        heard,
        [(PlayerState::Playing, 900.0), (PlayerState::Paused, 901.0)]
    );
}

/// What plays after the film.
fn next_film() -> Media {
    Media {
        url: "http://192.0.2.1:8080/cast/next.mp4".into(),
        title: Some("Another Film".into()),
        duration: Some(600.0),
        ..film()
    }
}

/// The next status that is of what's at `url`.
fn playing(events: &mut Receiver<Event>, url: &str) -> MediaStatus {
    let of =
        |event: &Event| matches!(event, Event::Media(status) if status.url.as_deref() == Some(url));
    match wait_for(events, of) {
        Some(Event::Media(status)) => status,
        _ => panic!("nothing of {url}"),
    }
}

/// Given what's next as it plays, a device goes on to it by itself, and
/// what it's told from then on is of that.
#[test]
fn a_device_goes_on_to_what_it_was_given_next() {
    let (fake, session, mut events) = casting();
    let first = playing(&mut events, &film().url);
    let load = Load {
        start: 3.0,
        active_tracks: vec![1],
        ..Load::default()
    };
    session.queue_next(&next_film(), &load).unwrap();
    {
        let state = fake.state();
        let insert = &state.received(MEDIA, "QUEUE_INSERT")[0].payload;
        assert_eq!(insert["mediaSessionId"], first.media_session);
        assert_eq!(
            insert["items"],
            json!([{
                "media": next_film().json(None),
                "autoplay": true,
                "startTime": 3.0,
                "preloadTime": 10.0,
                "activeTrackIds": [1],
            }])
        );
        assert_eq!(state.playing.as_ref().unwrap().media["title"], Value::Null);
        assert_eq!(
            state.playing.as_ref().unwrap().media["contentId"],
            film().url
        );
    }
    fake.go_on();
    let next = playing(&mut events, &next_film().url);
    assert_eq!(next.state, PlayerState::Playing);
    assert_eq!((next.position, next.duration), (3.0, Some(600.0)));
    assert_eq!(next.active_tracks, [1]);
    assert_ne!(next.item, first.item);
    assert_eq!(session.pause().unwrap().state, PlayerState::Paused);
    // It's what plays now: what's next is another.
    session.take_back_next().unwrap();
    assert!(fake.state().received(MEDIA, "QUEUE_REMOVE").is_empty());
    assert!(!has_ended(&mut events));
}

/// A device may number what it goes on to anew, say the film ended as it
/// gets the next, and say no more of that than which of its queue it is.
#[test]
fn a_device_goes_on_however_it_says_so() {
    let (fake, session, mut events) = casting();
    let first = playing(&mut events, &film().url);
    session.queue_next(&next_film(), &Load::default()).unwrap();
    let next_item = first.item.unwrap() + 1;
    let say = |status: Value| {
        fake.say(
            MEDIA,
            &json!({"type": "MEDIA_STATUS", "requestId": 0, "status": [status]}),
        )
    };
    say(json!({
        "mediaSessionId": first.media_session,
        "playerState": "IDLE",
        "idleReason": "FINISHED",
        "currentItemId": first.item,
        "loadingItemId": next_item,
    }));
    let between = playing(&mut events, &film().url);
    assert_eq!(between.state, PlayerState::Buffering, "not over");
    let renumbered = first.media_session + 7;
    say(json!({
        "mediaSessionId": renumbered,
        "playerState": "BUFFERING",
        "currentTime": 0.0,
        "currentItemId": next_item,
    }));
    let next = playing(&mut events, &next_film().url);
    assert_eq!(next.media_session, renumbered);
    // What's said late of the film is of no matter.
    say(json!({
        "mediaSessionId": first.media_session,
        "playerState": "IDLE",
        "idleReason": "FINISHED",
    }));
    say(json!({
        "mediaSessionId": renumbered,
        "playerState": "PLAYING",
        "currentTime": 1.0,
        "currentItemId": next_item,
    }));
    let heard = wait(&mut events);
    let Some(Event::Media(playing)) = heard else {
        panic!("{heard:?}")
    };
    assert_eq!(playing.state, PlayerState::Playing);
    assert_eq!(playing.url, Some(next_film().url), "as it said before");
}

/// It's asked what it does in whichever media session: one that went on in
/// another refuses to say anything of the one before.
#[test]
fn a_device_that_goes_on_in_another_media_session_is_asked_there() {
    let (fake, session, mut events) = casting();
    let first = playing(&mut events, &film().url);
    session.queue_next(&next_film(), &Load::default()).unwrap();
    fake.go_on_anew();
    let there = session.status().unwrap().expect("it plays");
    assert_eq!(there.url, Some(next_film().url));
    assert!(there.media_session > first.media_session);
    session.pause().unwrap();
    let state = fake.state();
    let asked = state.received(MEDIA, "GET_STATUS");
    assert_eq!(asked[0].payload["mediaSessionId"], Value::Null);
    let paused = &state.received(MEDIA, "PAUSE")[0].payload;
    assert_eq!(paused["mediaSessionId"], there.media_session);
}

/// What was to be next is taken back by its id, and once it's gone on to,
/// or replaced with all that's loaded, there's nothing to take back.
#[test]
fn what_is_next_is_taken_back() {
    let (fake, session, mut events) = casting();
    let first = playing(&mut events, &film().url);
    session.take_back_next().unwrap();
    session.queue_next(&next_film(), &Load::default()).unwrap();
    session.take_back_next().unwrap();
    session.take_back_next().unwrap();
    {
        let state = fake.state();
        let removed = state.received(MEDIA, "QUEUE_REMOVE");
        assert_eq!(removed.len(), 1);
        let next_item = first.item.unwrap() + 1;
        assert_eq!(removed[0].payload["itemIds"], json!([next_item]));
    }
    fake.finish();
    let over = playing(&mut events, &film().url);
    assert_eq!(over.state, PlayerState::Idle(Some(IdleReason::Finished)));

    session.queue_next(&next_film(), &Load::default()).unwrap();
    session.load(&film(), &Load::default()).unwrap();
    session.take_back_next().unwrap();
    assert_eq!(fake.state().received(MEDIA, "QUEUE_REMOVE").len(), 1);
}

/// One that takes no queue says so, and plays on what it plays.
#[test]
fn a_device_that_takes_nothing_next_refuses_it() {
    let (fake, session, _events) = casting();
    fake.state().refuse_queue = true;
    let refused = session.queue_next(&next_film(), &Load::default());
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");
    assert_eq!(session.play().unwrap().url, Some(film().url));
}

#[test]
fn a_refused_load_says_so() {
    let fake = FakeDevice::start(Kind::Tv);
    fake.state().refuse_load = true;
    let (session, _events) = Session::connect(&fake.device(), None).unwrap();
    assert!(matches!(
        session.load(&film(), &Load::default()),
        Err(Error::Refused { request, .. }) if request == "LOAD"
    ));
    assert!(
        matches!(session.play(), Err(Error::Protocol(_))),
        "nothing loaded"
    );
}

#[test]
fn the_cast_ends_when_the_device_goes_away() {
    let (fake, session, mut events) = casting();
    fake.go_away();
    assert_eq!(ended(&mut events), Some(Ended::Gone));
    assert!(matches!(session.play(), Err(Error::Ended)));
}

/// A device that stops answering is pinged while the silence lasts less
/// than a cast ends after, by the clock, and once it's lasted that long,
/// the cast ends, pinging no more.
#[test]
fn the_cast_ends_when_the_device_stops_answering() {
    let clock = Clock::stepped(Instant::now());
    let (fake, _session, mut events) = casting_by(clock.clone());
    fake.state().silent = true;
    let short = beats_to_silence() - 1;
    for beat in 1..=short {
        clock.step(HEARTBEAT_EVERY);
        assert!(fake.wait_for(|state| pings(state) >= beat || state.ended > 0));
        assert_eq!(pings(&fake.state()), beat, "pinged, not given up on yet");
    }
    // It has pinged the last, so it wasn't over then.
    assert!(!has_ended(&mut events), "not yet");
    clock.step(HEARTBEAT_EVERY);
    assert_eq!(ended(&mut events), Some(Ended::Gone));
    assert_eq!(pings(&fake.state()), short, "not pinged once given up on");
}

#[test]
fn the_cast_ends_when_the_app_closes() {
    let (fake, _session, mut events) = casting();
    fake.close_app();
    assert_eq!(ended(&mut events), Some(Ended::Stopped));
}

#[test]
fn the_cast_ends_when_another_app_launches() {
    let (fake, _session, mut events) = casting();
    fake.launch_another_app();
    assert_eq!(ended(&mut events), Some(Ended::Stopped));
}

#[test]
fn the_cast_ends_when_another_sender_plays_something_else() {
    let (fake, _session, mut events) = casting();
    fake.replace();
    assert_eq!(ended(&mut events), Some(Ended::Replaced));
}

/// Loading again isn't taken for another sender: what was loaded before
/// going idle, said before the next answer, doesn't end it, nor anything
/// said before it's let go of.
#[test]
fn loading_again_isnt_taken_for_another_sender() {
    let (_fake, session, mut events) = casting();
    let again = session.load(&film(), &Load::default()).unwrap();
    assert_eq!(session.pause().unwrap().media_session, again.media_session);
    drop(session);
    assert_eq!(ended(&mut events), None);
}

#[test]
fn stopping_closes_the_app_without_news() {
    let (fake, session, mut events) = casting();
    let app = fake.state().app.clone().unwrap();
    session.stop();
    let state = fake.state();
    assert!(state.app.is_none());
    assert_eq!(
        state.received(RECEIVER, "STOP")[0].payload["sessionId"],
        app.session
    );
    drop(state);
    // Its events end with it, saying nothing of it.
    assert_eq!(ended(&mut events), None);
}

#[test]
fn a_speaker_takes_a_cast_too() {
    let fake = FakeDevice::start(Kind::Speaker);
    let device = fake.device();
    assert!(!device.shows_video());
    let (session, _events) = Session::connect(&device, None).unwrap();
    let song = Media {
        url: "http://192.0.2.1:8080/cast/song.flac".into(),
        content_type: "audio/flac".into(),
        stream_type: StreamType::Buffered,
        title: None,
        song: None,
        cover: None,
        duration: None,
        text_tracks: Vec::new(),
        hls_segments: None,
    };
    assert_eq!(
        session.load(&song, &Load::default()).unwrap().state,
        PlayerState::Playing
    );
}

/// However much the device says that isn't read, a few events wait at
/// most, and how the cast ended still comes, last.
#[test]
fn how_a_cast_ended_comes_last_however_much_waits_unread() {
    let (fake, session, mut events) = casting();
    let ours = fake.state().app.as_ref().unwrap().session.clone();
    let at = |level: f64| {
        json!({
            "type": "RECEIVER_STATUS",
            "requestId": 0,
            "status": {
                "applications": [{"sessionId": ours}],
                "volume": {"level": level, "muted": false},
            },
        })
    };
    for thousandths in 1..=200 {
        fake.say(RECEIVER, &at(f64::from(thousandths) / 1000.0));
    }
    // Answered after all it said, so all of that is taken in by then.
    session.status().unwrap();
    let volume = session.volume().unwrap();
    assert!(
        (volume.level - 0.2).abs() < 1e-6,
        "every volume taken in, none read: {volume:?}"
    );
    fake.close_app();
    // Nothing more is said but how it ended, so they're read as it ends.
    let mut heard = Vec::new();
    while let Some(event) = wait(&mut events) {
        heard.push(event);
    }
    assert_eq!(heard.last(), Some(&Event::Ended(Ended::Stopped)));
    assert_eq!(heard.len(), network::events::MAX_WAITING + 1);
}
