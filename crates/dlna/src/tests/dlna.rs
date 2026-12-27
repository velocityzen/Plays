//! Against the fake renderer: finding it and losing it, what it plays,
//! loading with subtitles, driving it, what it does told by events and by
//! asking, and every way a session ends.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use network::events::{Receiver, wait, wait_for};

use crate::fake::{FakeRenderer, Kind as Renderer, SOMETHING_ELSE, State};
use crate::http::Url;
use crate::services::Offered;
use crate::session::{GONE_AFTER, POLL};
use crate::xml::Element;
use crate::*;

/// How the session ended, once it has; none if its events end without.
fn ended(events: &mut Receiver<Event>) -> Option<Ended> {
    match wait_for(events, |event| matches!(event, Event::Ended(_))) {
        Some(Event::Ended(why)) => Some(why),
        _ => None,
    }
}

fn status(events: &mut Receiver<Event>, wanted: impl Fn(&Status) -> bool) -> Option<Status> {
    match wait_for(
        events,
        |event| matches!(event, Event::Status(status) if wanted(status)),
    ) {
        Some(Event::Status(status)) => Some(status),
        _ => None,
    }
}

fn volume(events: &mut Receiver<Event>, wanted: Volume) -> bool {
    wait_for(events, |event| *event == Event::Volume(wanted)).is_some()
}

fn film() -> Media {
    Media {
        url: "http://192.0.2.1:8080/cast/media".into(),
        mime: "video/mpeg".into(),
        features: Some(
            "DLNA.ORG_OP=10;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000".into(),
        ),
        kind: Kind::Video,
        title: Some("A Film".into()),
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        duration: Some(5400.0),
        size: None,
        subtitles: Some(Subtitles {
            url: "http://192.0.2.1:8080/cast/subs.srt".into(),
            mime: "text/srt".into(),
        }),
    }
}

/// A session with a fake `renderer`, on a clock the test steps, playing
/// the film.
pub(crate) fn playing(renderer: Renderer) -> (FakeRenderer, Clock, Session, Receiver<Event>) {
    let (fake, clock, session, events) = stepped(renderer);
    session.load(&film()).unwrap();
    session.play().unwrap();
    (fake, clock, session, events)
}

#[test]
fn a_renderer_is_found_by_searching_and_lost_when_it_says_byebye() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (browser, mut found) = Browser::start_at(fake.search_at()).unwrap();
    let Some(Found::Added(device)) = wait(&mut found) else {
        panic!("found")
    };
    assert_eq!(device, fake.device());
    assert_eq!(device.name, "[TV] Fake");
    assert_eq!(browser.devices(), std::slice::from_ref(&device));
    assert!(fake.state().searches >= 1);

    fake.byebye(browser.listening_at().unwrap());
    assert_eq!(wait(&mut found), Some(Found::Removed(device)));
    assert!(browser.devices().is_empty());
}

#[test]
fn a_renderer_over_ipv6_is_found_and_heard_from() {
    let fake = FakeRenderer::start_at(Renderer::Tv, (Ipv6Addr::LOCALHOST, 0).into());
    let (browser, mut found) = Browser::start_at(fake.search_at()).unwrap();
    let Some(Found::Added(device)) = wait(&mut found) else {
        panic!("found by searching")
    };
    assert_eq!(device, fake.device());
    assert!(
        device.location.starts_with("http://[::1]:"),
        "{}",
        device.location
    );
    assert_eq!(
        device.address().map(|at| at.ip()),
        Some(Ipv6Addr::LOCALHOST.into())
    );
    let listening = browser.listening_at().unwrap();
    fake.byebye(listening);
    assert_eq!(wait(&mut found), Some(Found::Removed(device.clone())));
    fake.announce(listening);
    assert_eq!(
        wait(&mut found),
        Some(Found::Added(device.clone())),
        "found by its advert"
    );

    let (session, mut events) = Session::connect(&device).unwrap();
    assert!(
        volume(
            &mut events,
            Volume {
                level: 0.2,
                muted: false
            }
        ),
        "its events come"
    );
    let callback = fake.state().subscribers[0].callback.clone();
    assert!(callback.starts_with("http://[::1]:"), "{callback}");
    session.load(&film()).unwrap();
    session.play().unwrap();
    assert!(
        status(&mut events, |status| status.state
            == TransportState::Playing)
        .is_some()
    );
}

/// Lost once the browser's clock passes its max-age, and not before:
/// another heard of a second before then is found first.
#[test]
fn a_renderer_is_found_by_its_advert_and_lost_when_its_max_age_runs_out() {
    let (fake, other) = (
        FakeRenderer::start(Renderer::Tv),
        FakeRenderer::start(Renderer::Speaker),
    );
    for fake in [&fake, &other] {
        let mut state = fake.state();
        state.answers = false;
        state.max_age = 60;
    }
    let clock = Clock::stepped(Instant::now());
    let (browser, mut found) =
        Browser::start_at_with_clock(fake.search_at(), clock.clone()).unwrap();
    let listening = browser.listening_at().unwrap();
    fake.announce(listening);
    let Some(Found::Added(device)) = wait(&mut found) else {
        panic!("found by its advert")
    };
    clock.step(Duration::from_secs(59));
    other.announce(listening);
    assert_eq!(wait(&mut found), Some(Found::Added(other.device())));
    assert_eq!(browser.devices().len(), 2);
    clock.step(Duration::from_secs(1));
    assert_eq!(wait(&mut found), Some(Found::Removed(device)));
    assert_eq!(fake.state().searches, 0);
}

#[test]
fn what_it_plays_comes_from_its_protocol_info() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let capabilities = fake.device().capabilities().unwrap();
    assert_eq!(
        capabilities,
        Capability::parse_list(include_str!("../../fixtures/samsung-protocol-info.txt"))
    );
    assert!(
        capabilities
            .iter()
            .any(|it| it.takes("video/mpeg") && it.profile.as_deref() == Some("MPEG_TS_HD_NA"))
    );
    assert_eq!(fake.state().received("GetProtocolInfo").len(), 1);
}

#[test]
fn loading_carries_the_url_and_didl_with_the_subtitles_both_ways() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (session, _events) = Session::connect(&fake.device()).unwrap();
    session.load(&film()).unwrap();
    let state = fake.state();
    let call = state.received("SetAVTransportURI")[0];
    assert_eq!(call.arg("InstanceID"), Some("0"));
    assert_eq!(call.arg("CurrentURI"), Some(film().url.as_str()));
    let didl = Element::parse(call.arg("CurrentURIMetaData").unwrap()).unwrap();
    let item = didl.child("item").unwrap();
    assert_eq!(item.child_text("title"), Some("A Film"));
    let res: Vec<&Element> = item.children("res").collect();
    assert_eq!(res[0].text(), film().url);
    assert_eq!(
        res[0].attribute("protocolInfo"),
        Some(film().protocol_info().as_str())
    );
    assert_eq!(res[0].attribute("duration"), Some("1:30:00.000"));
    assert_eq!(res[1].text(), "http://192.0.2.1:8080/cast/subs.srt");
    assert_eq!(
        res[1].attribute("protocolInfo"),
        Some("http-get:*:text/srt:*")
    );
    let caption = item.child("CaptionInfoEx").unwrap();
    assert_eq!(caption.text(), "http://192.0.2.1:8080/cast/subs.srt");
    assert_eq!(caption.attribute("type"), Some("srt"));
    assert_eq!(state.transport, "STOPPED");
}

#[test]
fn play_pause_seek_and_volume_reach_it() {
    let (fake, _clock, session, _events) = playing(Renderer::Tv);
    assert_eq!(fake.state().transport, "PLAYING");
    assert_eq!(fake.state().received("Play")[0].arg("Speed"), Some("1"));
    session.pause().unwrap();
    assert_eq!(fake.state().transport, "PAUSED_PLAYBACK");
    assert_eq!(session.transport_state().unwrap(), TransportState::Paused);
    session.seek(61.9).unwrap();
    {
        let state = fake.state();
        let seek = state.received("Seek")[0];
        assert_eq!(seek.arg("Unit"), Some("REL_TIME"));
        assert_eq!(seek.arg("Target"), Some("0:01:01"));
    }
    assert_eq!(
        session.position().unwrap(),
        Position {
            track_uri: Some(film().url),
            position: Some(61.0),
            duration: Some(5400.0),
        }
    );
    session.set_volume(0.35).unwrap();
    session.set_muted(true).unwrap();
    {
        let state = fake.state();
        assert_eq!(state.volume, 35);
        assert!(state.muted);
        let set = state.received("SetVolume")[0];
        assert_eq!(set.arg("Channel"), Some("Master"));
        assert_eq!(set.arg("DesiredVolume"), Some("35"));
    }
    assert_eq!(
        session.volume().unwrap(),
        Volume {
            level: 0.35,
            muted: true
        }
    );
}

#[test]
fn a_speaker_that_seeks_only_by_absolute_time_is_sought_so() {
    let (fake, _clock, session, _events) = playing(Renderer::Speaker);
    session.seek(10.0).unwrap();
    let state = fake.state();
    let units: Vec<Option<&str>> = state
        .received("Seek")
        .iter()
        .map(|seek| seek.arg("Unit"))
        .collect();
    assert_eq!(units, [Some("REL_TIME"), Some("ABS_TIME")]);
    assert_eq!(state.position, 10.0);
}

#[test]
fn refusals_say_why_as_upnp_does() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (session, _events) = Session::connect(&fake.device()).unwrap();
    assert!(matches!(
        session.play(),
        Err(Error::Upnp { fault: Fault::TransitionNotAvailable, code: 701, ref action, .. })
            if action == "Play"
    ));
    fake.state().refuse.push(("SetAVTransportURI".into(), 714));
    assert!(matches!(
        session.load(&film()),
        Err(Error::Upnp {
            fault: Fault::IllegalMimeType,
            ..
        })
    ));
    fake.state().refuse.clear();
    session.set_volume(0.5).unwrap();
    fake.state().refuse.push(("SetVolume".into(), 702));
    assert!(matches!(
        session.set_volume(0.5),
        Err(Error::Upnp {
            fault: Fault::InvalidInstanceId,
            code: 702,
            ..
        })
    ));
}

#[test]
fn loading_while_it_plays_stops_it_first_when_it_must() {
    let (fake, _clock, session, _events) = playing(Renderer::Tv);
    fake.state().locked_while_playing = true;
    let mut next = film();
    next.url = "http://192.0.2.1:8080/cast/next".into();
    session.load(&next).unwrap();
    let state = fake.state();
    // Asked where it is among them, as it may be.
    let actions: Vec<&str> = state
        .calls
        .iter()
        .map(|call| call.action.as_str())
        .filter(|action| !action.starts_with("Get"))
        .collect();
    assert!(
        actions.ends_with(&["SetAVTransportURI", "Stop", "SetAVTransportURI"]),
        "{actions:?}"
    );
    assert_eq!(state.uri, next.url);
}

/// What plays after the film.
fn next_film() -> Media {
    Media {
        url: "http://192.0.2.1:8080/cast/next".into(),
        title: Some("Another Film".into()),
        duration: Some(600.0),
        ..film()
    }
}

/// Given what's next as it plays, a renderer goes on to it by itself, and
/// says by event that it plays that: still what it was given here.
#[test]
fn a_renderer_goes_on_to_what_it_was_given_next() {
    let (fake, clock, session, mut events) = playing(Renderer::Tv);
    let plays = |wanted: &str| {
        let wanted = wanted.to_owned();
        move |status: &Status| status.url.as_ref() == Some(&wanted)
    };
    // Heard to play it: asked where it is before that, it might say it's
    // in what's next with the event that it plays yet to come.
    let first = status(&mut events, |status| {
        plays(&film().url)(status) && status.state == TransportState::Playing
    })
    .unwrap();
    assert_eq!(first.duration, film().duration);
    session.set_next(Some(&next_film())).unwrap();
    assert_eq!(
        fake.state().next,
        Some((next_film().url, next_film().didl()))
    );
    assert_eq!(fake.state().uri, film().url, "it plays on");
    fake.go_on();
    let next = status(&mut events, plays(&next_film().url)).unwrap();
    assert_eq!(next.state, TransportState::Playing);
    assert_eq!(next.duration, next_film().duration);
    assert_eq!(next.url_at, Some(clock.now()));
    // Asked where it is since, it's there still, and it goes on.
    polled(&fake, &clock, POLL);
    polled(&fake, &clock, POLL);
    assert_eq!(session.status().url, Some(next_film().url));
    session.pause().unwrap();
}

/// One that goes on as it's asked where it is isn't heard back in what it
/// played before: the answer, on its way, is of that.
#[test]
fn a_renderer_that_goes_on_as_it_is_asked_stays_there() {
    let (fake, clock, session, mut events) = playing(Renderer::Tv);
    session.set_next(Some(&next_film())).unwrap();
    // Its events heard, it's asked only where it is.
    let plays = |status: &Status| status.state == TransportState::Playing;
    assert!(status(&mut events, plays).is_some());
    polled(&fake, &clock, POLL);
    polled(&fake, &clock, POLL);
    {
        let mut state = fake.state();
        state.position = 59.0;
        state.answers_held = true;
    }
    clock.step(POLL);
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    let held = fake.state().calls.last().map(|call| call.action.clone());
    assert_eq!(held.as_deref(), Some("GetPositionInfo"));
    fake.go_on();
    let there = |status: &Status| status.url == Some(next_film().url);
    assert!(status(&mut events, there).is_some());
    fake.state().answers_held = false;
    clock.until_waiting(1);
    let now = session.status();
    assert_eq!(now.url, Some(next_film().url));
    assert_eq!(now.duration, next_film().duration);
    assert_ne!(now.position, Some(59.0));
    while let Ok(event) = events.try_recv() {
        assert!(
            !matches!(&event, Event::Status(status) if !there(status)),
            "{event:?}"
        );
    }
}

/// One without events is asked what it plays along with where it is.
#[test]
fn a_renderer_without_events_is_asked_what_it_went_on_to() {
    let (fake, clock, session, _events) = playing(Renderer::Speaker);
    polled(&fake, &clock, POLL);
    polled(&fake, &clock, POLL);
    assert_eq!(session.status().url, Some(film().url));
    session.set_next(Some(&next_film())).unwrap();
    fake.go_on();
    polled(&fake, &clock, POLL);
    polled(&fake, &clock, POLL);
    let status = session.status();
    assert_eq!(status.url, Some(next_film().url));
    assert_eq!(status.duration, next_film().duration);
}

/// What was to be next is called off with nothing. A renderer that went on
/// to it by then still plays what it was given here, and says so.
#[test]
fn what_is_next_is_called_off() {
    let (fake, _clock, session, mut events) = playing(Renderer::Tv);
    session.set_next(Some(&next_film())).unwrap();
    let called_off = fake.state().next.clone();
    session.set_next(None).unwrap();
    assert_eq!(fake.state().next, None);
    fake.state().next = called_off;
    fake.go_on();
    let went_on = status(&mut events, |status| status.url == Some(next_film().url));
    assert!(went_on.is_some(), "not taken for another's");
}

/// One that can't go on by itself says so, and plays on what it plays.
#[test]
fn a_renderer_that_takes_nothing_next_refuses_it() {
    let (fake, _clock, session, _events) = playing(Renderer::Tv);
    fake.state()
        .refuse
        .push(("SetNextAVTransportURI".into(), 401));
    assert!(matches!(
        session.set_next(Some(&next_film())),
        Err(Error::Upnp {
            fault: Fault::InvalidAction,
            ..
        })
    ));
    session.pause().unwrap();
    assert_eq!(fake.state().uri, film().url);
}

#[test]
fn events_tell_what_it_does() {
    let (fake, clock, session, mut events) = stepped(Renderer::Tv);
    assert_eq!(fake.state().subscribers.len(), 2);
    assert!(
        volume(
            &mut events,
            Volume {
                level: 0.2,
                muted: false
            }
        ),
        "the first event says the volume"
    );
    session.load(&film()).unwrap();
    session.play().unwrap();
    let playing = status(&mut events, |status| {
        status.state == TransportState::Playing
    });
    assert_eq!(playing.unwrap().duration, Some(5400.0));
    fake.turn_volume(70);
    assert!(volume(
        &mut events,
        Volume {
            level: 0.7,
            muted: false
        }
    ));
    fake.finish();
    assert!(
        status(&mut events, |status| status.state
            == TransportState::Stopped)
        .is_some()
    );
    // Asking doesn't ask what events tell, the volume included, which
    // it would have by the sixth.
    while asked(&fake, "GetPositionInfo") < 6 {
        polled(&fake, &clock, POLL);
    }
    assert!(fake.state().received("GetTransportInfo").is_empty());
    assert!(fake.state().received("GetVolume").is_empty());
    assert_eq!(session.status().state, TransportState::Stopped);
}

/// This computer's address on its network: as far as the events listener
/// can tell, someone else on it. None off a network.
fn elsewhere_on_the_network() -> Option<IpAddr> {
    if_addrs::get_if_addrs()
        .unwrap()
        .into_iter()
        .find(|interface| !interface.is_loopback() && interface.ip().is_ipv4())
        .map(|interface| interface.ip())
}

/// Send the event `body` to `callback`, as subscription `sid`, from `from`.
fn notify_from(from: IpAddr, callback: &str, sid: &str, body: &str) {
    let url = Url::parse(callback).unwrap();
    let to = url.addresses().unwrap()[0];
    let socket = socket2::Socket::new(
        socket2::Domain::for_address(to),
        socket2::Type::STREAM,
        None,
    )
    .unwrap();
    socket.bind(&SocketAddr::new(from, 0).into()).unwrap();
    socket.connect(&to.into()).unwrap();
    let mut stream = TcpStream::from(socket);
    let _ = write!(
        stream,
        "NOTIFY {} HTTP/1.1\r\nHost: {}\r\nContent-Type: text/xml\r\n\
         NT: upnp:event\r\nNTS: upnp:propchange\r\nSID: {sid}\r\nSEQ: 1\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        url.path,
        url.authority(),
        body.len()
    );
    // Till it's answered, or turned away.
    let _ = stream.read_to_end(&mut Vec::new());
}

/// Events come from the renderer alone: one from elsewhere on the network,
/// as anyone there could send, isn't heard.
#[test]
fn an_event_from_elsewhere_is_not_heard() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (clock, _session, mut events) = connected(&fake);
    let quiet = Volume {
        level: 0.2,
        muted: false,
    };
    // Its events not heard, it's asked its volume as it's first asked
    // where it is.
    polled(&fake, &clock, POLL);
    assert!(volume(&mut events, quiet), "asked");
    let (callback, sid, loud, half) = {
        let mut state = fake.state();
        let subscriber = state
            .subscribers
            .iter()
            .find(|subscriber| subscriber.service == Offered::RenderingControl.kind())
            .cloned()
            .unwrap();
        state.volume = 90;
        let loud = state.last_change(Offered::RenderingControl);
        state.volume = 50;
        let half = state.last_change(Offered::RenderingControl);
        state.volume = 20;
        (subscriber.callback, subscriber.sid, loud, half)
    };
    let (heard, halfway) = (
        Volume {
            level: 0.9,
            muted: false,
        },
        Volume {
            level: 0.5,
            muted: false,
        },
    );

    let Some(elsewhere) = elsewhere_on_the_network() else {
        test_skipped::skip(
            test_skipped::Need::Network,
            "no address but this computer's own to send from",
        );
        return;
    };
    let renderer = IpAddr::V4(Ipv4Addr::LOCALHOST);
    notify_from(elsewhere, &callback, &sid, &loud);
    // Events are heard one at a time, in the order they come: one from the
    // renderer after it is heard after it would be.
    notify_from(renderer, &callback, &sid, &half);
    let mut before = Vec::new();
    let half_heard = wait_for(&mut events, |event| {
        before.push(event.clone());
        *event == Event::Volume(halfway)
    });
    assert!(half_heard.is_some(), "the renderer's heard");
    assert!(
        !before.contains(&Event::Volume(heard)),
        "heard from {elsewhere}"
    );
    // The same from the renderer's address is heard.
    notify_from(renderer, &callback, &sid, &loud);
    assert!(volume(&mut events, heard));
}

#[test]
fn without_events_it_is_asked() {
    let (fake, clock, session, mut events) = playing(Renderer::Speaker);
    assert!(fake.state().subscribers.is_empty());
    let mut asked = Asked::new(&fake, &clock, &mut events);
    assert!(
        asked
            .status(|status| status.state == TransportState::Playing)
            .is_some()
    );
    fake.state().position = 30.0;
    assert!(
        asked
            .status(|status| status.position == Some(30.0))
            .is_some()
    );
    fake.state().volume = 55;
    assert!(asked.volume(Volume {
        level: 0.55,
        muted: false
    }));
    fake.state().transport = "PAUSED_PLAYBACK".into();
    assert!(
        asked
            .status(|status| status.state == TransportState::Paused)
            .is_some()
    );
    drop(session);
}

/// A speaker that starts playing somewhere else while it's asked what it
/// does and where it is, whichever answer that comes after, is said to
/// play there, and never where it was.
#[test]
fn starting_between_two_questions_is_heard_where_it_starts() {
    for after in ["GetTransportInfo", "GetPositionInfo"] {
        let (fake, clock, session, mut events) = stepped(Renderer::Speaker);
        session.load(&film()).unwrap();
        fake.state().plays_after = Some((after.into(), 30.0));
        let playing = Asked::new(&fake, &clock, &mut events)
            .status(|status| status.state == TransportState::Playing);
        assert_eq!(
            playing.and_then(|status| status.position),
            Some(30.0),
            "starting after {after}"
        );
        drop(session);
    }
}

/// What it's heard to do goes with where it was heard to be since: a TV
/// whose events say it plays, and not where, is asked where at once, even
/// asked seldom; a speaker is asked what it does, then where.
#[test]
fn what_it_does_goes_with_where_it_was_heard_since() {
    for renderer in [Renderer::Tv, Renderer::Speaker] {
        // Somewhere new, and where it was.
        for at in [30.0, 0.0] {
            let (fake, clock, session, mut events) = stepped(renderer);
            if renderer == Renderer::Tv {
                session.poll_every(Some(Duration::from_secs(60)));
            }
            // A TV is asked where it is as its events come, its minute
            // never up; a speaker as its clock's stepped.
            let mut heard = |wanted: &dyn Fn(&Status) -> bool| match renderer {
                Renderer::Tv => status(&mut events, wanted),
                Renderer::Speaker => Asked::new(&fake, &clock, &mut events).status(wanted),
            };
            // Loaded, then played, later than it was last heard.
            clock.step(Duration::from_millis(1));
            session.load(&film()).unwrap();
            let heard_since = |status: &Status| status.position_at >= status.state_at;
            let stopped =
                heard(&|status| status.state == TransportState::Stopped && heard_since(status));
            assert_eq!(stopped.and_then(|status| status.position), Some(0.0));
            clock.step(Duration::from_millis(1));
            fake.state().plays_after = Some(("Play".into(), at));
            session.play().unwrap();
            // A speaker is asked what it does, then where: both come at once.
            let asked = renderer == Renderer::Speaker;
            let playing = heard(&|status| {
                status.state == TransportState::Playing && (asked || heard_since(status))
            })
            .expect("playing");
            assert!(heard_since(&playing), "{renderer:?} heard where it plays");
            assert_eq!(playing.position, Some(at), "{renderer:?} starting at {at}");
        }
    }
}

/// A TV that takes subscriptions but whose events never come, as when a
/// firewall stops them, is asked what it does instead.
#[test]
fn a_tv_whose_events_never_come_is_asked() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (clock, session, mut events) = connected(&fake);
    assert_eq!(fake.state().subscribers.len(), 2, "subscribed");
    session.load(&film()).unwrap();
    session.play().unwrap();
    let mut asked = Asked::new(&fake, &clock, &mut events);
    assert!(
        asked
            .status(|status| status.state == TransportState::Playing)
            .is_some()
    );
    fake.state().transport = "PAUSED_PLAYBACK".into();
    assert!(
        asked
            .status(|status| status.state == TransportState::Paused)
            .is_some()
    );
    fake.state().volume = 55;
    assert!(asked.volume(Volume {
        level: 0.55,
        muted: false
    }));
    fake.finish();
    assert!(
        asked
            .status(|status| status.state == TransportState::Stopped)
            .is_some()
    );
}

/// Where `fake`'s events of what it does go, and one that says it does
/// `transport`.
fn event_of(fake: &FakeRenderer, transport: &str) -> (String, String, String) {
    event_as(fake, Offered::AvTransport, |state| {
        state.transport = transport.to_owned();
    })
}

/// Where `fake`'s events of `service` go, and what one says where it's as
/// `change` has it: it isn't.
fn event_as(
    fake: &FakeRenderer,
    service: Offered,
    change: impl FnOnce(&mut State),
) -> (String, String, String) {
    let mut state = fake.state();
    let subscriber = state
        .subscribers
        .iter()
        .find(|subscriber| subscriber.service == service.kind())
        .cloned()
        .expect("subscribed to it");
    let is = (state.transport.clone(), state.uri.clone(), state.volume);
    change(&mut state);
    let body = state.last_change(service);
    (state.transport, state.uri, state.volume) = is;
    (subscriber.callback, subscriber.sid, body)
}

/// Have `fake` say, late or not, that it does `transport`.
fn says(fake: &FakeRenderer, transport: &str) {
    let (callback, sid, body) = event_of(fake, transport);
    notify_from(IpAddr::V4(Ipv4Addr::LOCALHOST), &callback, &sid, &body);
}

/// What the session told of since `events` were last looked at, with every
/// event `fake` sent it till now taken in: they're taken in turn, and this
/// has it say a volume of `level`, unlike the last, after them.
fn told_till_now(fake: &FakeRenderer, events: &mut Receiver<Event>, level: u32) -> Vec<Event> {
    let (callback, sid, body) = event_as(fake, Offered::RenderingControl, |state| {
        state.volume = level;
    });
    notify_from(IpAddr::V4(Ipv4Addr::LOCALHOST), &callback, &sid, &body);
    let last = Event::Volume(Volume {
        level: level as f32 / 100.0,
        muted: false,
    });
    let mut told = Vec::new();
    let heard = wait_for(events, |event| {
        told.push(event.clone());
        *event == last
    });
    assert!(heard.is_some());
    told.pop();
    told
}

/// A TV whose events come late, playing the film, and asked so: the
/// events of it are yet to come.
fn asked_and_playing() -> (FakeRenderer, Clock, Session, Receiver<Event>) {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (clock, session, mut events) = connected(&fake);
    session.load(&film()).unwrap();
    session.play().unwrap();
    let playing = Asked::new(&fake, &clock, &mut events)
        .status(|status| status.state == TransportState::Playing);
    assert!(playing.is_some());
    (fake, clock, session, events)
}

/// Events that come once it was asked, but say what it did before, aren't
/// taken for what it does now: it's asked again. Once they've caught up,
/// each is taken as it comes.
#[test]
fn events_from_before_it_was_asked_are_not_news() {
    let (fake, clock, session, mut events) = asked_and_playing();
    for before in ["NO_MEDIA_PRESENT", "STOPPED"] {
        let times = asked(&fake, "GetTransportInfo");
        says(&fake, before);
        assert!(fake.wait_for(|state| state.received("GetTransportInfo").len() > times));
        clock.until_waiting(1);
        assert_eq!(session.status().state, TransportState::Playing, "{before}");
    }
    says(&fake, "PLAYING");
    // Asked no more: it's still said to play then.
    let times = asked(&fake, "GetTransportInfo");
    says(&fake, "PAUSED_PLAYBACK");
    let mut heard = Vec::new();
    let paused = wait_for(&mut events, |event| {
        if let Event::Status(status) = event {
            heard.push(status.state.clone());
        }
        heard.last() == Some(&TransportState::Paused)
    });
    assert!(paused.is_some());
    assert!(!heard.contains(&TransportState::Stopped), "{heard:?}");
    assert!(!heard.contains(&TransportState::NoMedia), "{heard:?}");
    assert_eq!(asked(&fake, "GetTransportInfo"), times);
}

/// An event that says something else than it did when asked, as it does
/// now, is heard once it's asked again, and those after it as they come.
#[test]
fn an_event_that_is_news_is_heard_once_it_is_asked() {
    let (fake, _clock, _session, mut events) = asked_and_playing();
    // The event that it plays never came.
    fake.state().transport = "PAUSED_PLAYBACK".into();
    let times = asked(&fake, "GetTransportInfo");
    says(&fake, "PAUSED_PLAYBACK");
    assert!(status(&mut events, |it| it.state == TransportState::Paused).is_some());
    assert_eq!(asked(&fake, "GetTransportInfo"), times + 1);
    says(&fake, "STOPPED");
    assert!(status(&mut events, |it| it.state == TransportState::Stopped).is_some());
    assert_eq!(asked(&fake, "GetTransportInfo"), times + 1, "not asked");
}

/// An event that comes as it's asked is newer than the answer, which was on
/// its way: it's asked again, not taken to do what it did before.
#[test]
fn an_event_as_it_is_asked_is_newer_than_the_answer() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (clock, session, mut events) = connected(&fake);
    session.load(&film()).unwrap();
    session.play().unwrap();
    fake.state().answers_held = true;
    clock.until_waiting(1);
    clock.step(POLL);
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    let held = fake.state().calls.last().map(|call| call.action.clone());
    assert_eq!(held.as_deref(), Some("GetTransportInfo"));
    fake.state().transport = "PAUSED_PLAYBACK".into();
    says(&fake, "PAUSED_PLAYBACK");
    assert!(status(&mut events, |it| it.state == TransportState::Paused).is_some());
    fake.state().answers_held = false;
    assert!(fake.wait_for(|state| state.received("GetTransportInfo").len() == 2));
    clock.until_waiting(1);
    assert_eq!(session.status().state, TransportState::Paused);
    while let Ok(event) = events.try_recv() {
        let playing =
            matches!(&event, Event::Status(status) if status.state == TransportState::Playing);
        assert!(!playing, "{event:?}");
    }
}

/// A TV playing the film, heard to by an event, and none of its events
/// come from then on: only as it's asked does it say more. Those it sent
/// are taken in, and it was asked what they had it asked.
fn heard_playing() -> (FakeRenderer, Clock, Session, Receiver<Event>) {
    let (fake, clock, session, mut events) = playing(Renderer::Tv);
    assert!(status(&mut events, |it| it.state == TransportState::Playing).is_some());
    // Back once it has sent them all.
    fake.turn_volume(30);
    fake.state().silent = true;
    told_till_now(&fake, &mut events, 20);
    clock.until_waiting(1);
    (fake, clock, session, events)
}

/// A TV that goes on to what's next by itself, just before it's given
/// something else, may say so only once it has that: it's asked what it
/// does and plays, and isn't said to play what it went on to, whether it
/// was heard to play what it was given, paused since, or is yet to be.
#[test]
fn what_it_went_on_to_before_it_was_given_another_is_not_what_it_plays() {
    let other = Media {
        url: "http://192.0.2.1:8080/cast/other".into(),
        ..film()
    };
    let next = Some(next_film().url);
    for (heard_to_play, does) in [
        (false, "PLAYING"),
        // Over by the time it's asked.
        (false, "STOPPED"),
        (true, "PAUSED_PLAYBACK"),
    ] {
        let (fake, clock, session, mut events) = heard_playing();
        session.set_next(Some(&next_film())).unwrap();
        session.load(&other).unwrap();
        session.play().unwrap();
        if heard_to_play {
            polled(&fake, &clock, POLL);
            assert_eq!(session.status().state, TransportState::Playing);
        }
        fake.state().transport = does.into();
        told_till_now(&fake, &mut events, 40);
        let polls = asked(&fake, "GetPositionInfo");
        let (callback, sid, body) = event_as(&fake, Offered::AvTransport, |state| {
            state.uri = next_film().url;
            state.transport = "PLAYING".into();
        });
        notify_from(IpAddr::V4(Ipv4Addr::LOCALHOST), &callback, &sid, &body);
        let told = told_till_now(&fake, &mut events, 60);
        let strayed = |event: &Event| matches!(event, Event::Status(it) if it.url == next);
        assert!(!told.iter().any(strayed), "{told:?}");
        clock.until_waiting(1);
        assert_eq!(asked(&fake, "GetPositionInfo"), polls + 1, "asked at once");
        let status = session.status();
        assert_eq!(status.state, TransportState::parse(does));
        assert_eq!(status.url.as_ref(), Some(&other.url));

        // That it plays what it was given last is still news.
        if !heard_to_play {
            says(&fake, "PLAYING");
            told_till_now(&fake, &mut events, 70);
            assert_eq!(session.status().state, TransportState::Playing);
            clock.until_waiting(1);
        }

        // Given what it went on to itself, it does play it.
        fake.state().transport = "PLAYING".into();
        session.load(&next_film()).unwrap();
        session.play().unwrap();
        notify_from(IpAddr::V4(Ipv4Addr::LOCALHOST), &callback, &sid, &body);
        told_till_now(&fake, &mut events, 80);
        clock.until_waiting(1);
        let status = session.status();
        assert_eq!(
            (status.state, status.url),
            (TransportState::Playing, next.clone())
        );
    }
}

/// Given the film again as it plays, it gets going till it's heard to play:
/// what it was heard doing till then, it did before. Its events of that come
/// late, and those of being given it twice may be mixed up: it's asked of
/// each that says it stopped, and never said to have. Once it does stop,
/// that's heard as it's said.
#[test]
fn one_given_the_film_again_is_not_said_to_stop_late() {
    let (fake, clock, session, mut events) = heard_playing();
    for _ in 0..2 {
        session.load(&film()).unwrap();
        assert_eq!(session.status().state, TransportState::Transitioning);
        session.play().unwrap();
    }
    polled(&fake, &clock, POLL);
    assert_eq!(session.status().state, TransportState::Playing);
    while events.try_recv().is_ok() {}
    for late in ["STOPPED", "PLAYING", "NO_MEDIA_PRESENT", "PLAYING"] {
        let times = asked(&fake, "GetPositionInfo");
        says(&fake, late);
        if late != "PLAYING" {
            assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() > times));
            clock.until_waiting(1);
        }
        assert_eq!(session.status().state, TransportState::Playing);
    }
    while let Ok(event) = events.try_recv() {
        let playing =
            matches!(&event, Event::Status(status) if status.state == TransportState::Playing);
        assert!(playing, "{event:?}");
    }
    fake.state().transport = "STOPPED".into();
    says(&fake, "STOPPED");
    assert!(status(&mut events, |it| it.state == TransportState::Stopped).is_some());
}

/// What a TV that's `playing` is heard to do once it's given the film again,
/// each time told to play it or not, and says `late` what it did, one after
/// the other: when asked, it says it's stopped.
fn heard_of_one_given_again(
    playing: (FakeRenderer, Clock, Session, Receiver<Event>),
    told_to_play: &[bool],
    late: &[&str],
) -> Vec<TransportState> {
    let (fake, clock, session, mut events) = playing;
    for told_to_play in told_to_play {
        session.load(&film()).unwrap();
        if *told_to_play {
            session.play().unwrap();
        }
    }
    while events.try_recv().is_ok() {}
    fake.state().transport = "STOPPED".into();
    for late in late {
        clock.until_waiting(1);
        let polls = asked(&fake, "GetPositionInfo");
        let news = session.status().state != TransportState::parse(late);
        says(&fake, late);
        // It's asked what it does, or where it is as it plays.
        assert!(!news || fake.wait_for(|state| state.received("GetPositionInfo").len() > polls));
        clock.until_waiting(1);
    }
    let mut heard = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::Status(status) = event {
            heard.push(status.state);
        }
    }
    heard.dedup();
    heard
}

/// One that's given the film again near its end plays it, though that's
/// over by the time it's asked. Given it twice, the first time it says that
/// it plays may be of the first, with the second yet to play.
#[test]
fn one_given_the_film_again_is_heard_to_play_what_it_was_given_last() {
    use TransportState::{Playing, Stopped};
    let once = ["STOPPED", "PLAYING", "STOPPED"];
    let twice = ["STOPPED", "PLAYING", "STOPPED", "PLAYING", "STOPPED"];
    let played = [Stopped, Playing, Stopped];
    let heard = |told: &[bool], late| heard_of_one_given_again(heard_playing(), told, late);
    assert_eq!(heard(&[true], &once), played);
    assert_eq!(heard(&[true, true], &once), [Stopped]);
    assert_eq!(heard(&[true, true], &twice), played);
    assert_eq!(heard(&[true, false], &once), [Stopped], "of the first");
    assert_eq!(heard(&[false, true], &once), played);
    // That it plays the first of all is yet to be said too.
    let heard = |told: &[bool], late| heard_of_one_given_again(asked_and_playing(), told, late);
    assert_eq!(heard(&[true], &once), [Stopped]);
    assert_eq!(heard(&[true], &twice), played);
    assert_eq!(heard(&[false], &once), [Stopped]);
}

/// What it's given first, it's heard to play and to stop by its events
/// alone.
#[test]
fn one_given_a_film_once_is_not_asked_whether_it_stopped() {
    let (fake, _clock, _session, mut events) = heard_playing();
    fake.state().transport = "STOPPED".into();
    says(&fake, "STOPPED");
    assert!(status(&mut events, |it| it.state == TransportState::Stopped).is_some());
    assert_eq!(asked(&fake, "GetTransportInfo"), 0);
}

/// One that refuses another film plays on what it has, and is said to.
#[test]
fn one_that_refuses_another_film_plays_on() {
    let (fake, _clock, session, _events) = heard_playing();
    fake.state().refuse.push(("SetAVTransportURI".into(), 716));
    assert!(session.load(&next_film()).is_err());
    assert_eq!(session.status().state, TransportState::Playing);
}

/// Once it took that it's to pause, it's paused, and said to be at once,
/// not only as its event comes; and told to play on, it gets going, till
/// it's heard to play.
#[test]
fn what_it_took_it_does_before_it_says_so() {
    let (fake, clock, session, mut events) = heard_playing();
    session.pause().unwrap();
    assert_eq!(session.status().state, TransportState::Paused);
    assert!(status(&mut events, |it| it.state == TransportState::Paused).is_some());
    session.play().unwrap();
    assert_eq!(session.status().state, TransportState::Transitioning);
    polled(&fake, &clock, POLL);
    assert_eq!(session.status().state, TransportState::Playing);
}

/// An event from before it was told, come late, isn't taken for what it
/// does since.
#[test]
fn an_event_from_before_it_was_told_is_not_news() {
    for (before, now) in [
        ("PLAYING", TransportState::Paused),
        ("PAUSED_PLAYBACK", TransportState::Playing),
    ] {
        let (fake, clock, session, _events) = heard_playing();
        session.pause().unwrap();
        if now == TransportState::Playing {
            session.play().unwrap();
        }
        let times = asked(&fake, "GetTransportInfo");
        says(&fake, before);
        assert!(fake.wait_for(|state| state.received("GetTransportInfo").len() > times));
        clock.until_waiting(1);
        assert_eq!(session.status().state, now, "{before}");
    }
}

/// Paused before it was ever heard to play, as its events come late, it's
/// paused: the event that it plays, come after, isn't taken for that.
#[test]
fn one_paused_before_it_is_heard_to_play_is_paused() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (clock, session, mut events) = connected(&fake);
    session.load(&film()).unwrap();
    session.play().unwrap();
    assert_ne!(session.status().state, TransportState::Playing);
    session.pause().unwrap();
    assert_eq!(session.status().state, TransportState::Paused);
    let times = asked(&fake, "GetTransportInfo");
    says(&fake, "PLAYING");
    assert!(fake.wait_for(|state| state.received("GetTransportInfo").len() > times));
    clock.until_waiting(1);
    assert_eq!(session.status().state, TransportState::Paused);
    while let Ok(event) = events.try_recv() {
        let playing =
            matches!(&event, Event::Status(status) if status.state == TransportState::Playing);
        assert!(!playing, "{event:?}");
    }
}

/// One that plays, told to play, plays on: it isn't getting going again.
#[test]
fn one_that_plays_told_to_play_plays_on() {
    let (_fake, _clock, session, _events) = heard_playing();
    session.play().unwrap();
    assert_eq!(session.status().state, TransportState::Playing);
}

/// One that takes that it's to pause, and plays on all the same, is asked
/// what it does, and said to play.
#[test]
fn one_that_plays_on_though_told_to_pause_is_heard_to() {
    let (fake, clock, session, _events) = heard_playing();
    fake.state().plays_after = Some(("Pause".into(), 7.0));
    session.pause().unwrap();
    polled(&fake, &clock, POLL);
    let status = session.status();
    assert_eq!(status.state, TransportState::Playing);
    assert_eq!(status.position, Some(7.0));
}

/// One that refuses to pause does what it did.
#[test]
fn one_that_refuses_to_pause_plays_on() {
    let (fake, _clock, session, _events) = heard_playing();
    fake.state().refuse.push(("Pause".into(), 701));
    assert!(session.pause().is_err());
    assert_eq!(session.status().state, TransportState::Playing);
}

/// A session with a fake `renderer`, on a clock the test steps: it's
/// asked where it is only as that's stepped, or as it's woken.
fn stepped(renderer: Renderer) -> (FakeRenderer, Clock, Session, Receiver<Event>) {
    let fake = FakeRenderer::start(renderer);
    let (clock, session, events) = connected(&fake);
    (fake, clock, session, events)
}

/// A session with `fake`, as `stepped`.
fn connected(fake: &FakeRenderer) -> (Clock, Session, Receiver<Event>) {
    let clock = Clock::stepped(Instant::now());
    let (session, events) = Session::connect_with_clock(&fake.device(), clock.clone()).unwrap();
    (clock, session, events)
}

/// How many times it's been asked to do `action`.
fn asked(fake: &FakeRenderer, action: &str) -> usize {
    fake.state().received(action).len()
}

/// Step `clock` on `by` once the session's polling waits on it, then wait
/// for the poll that brings to be done, and the next waited for.
fn polled(fake: &FakeRenderer, clock: &Clock, by: Duration) {
    clock.until_waiting(1);
    let polls = asked(fake, "GetPositionInfo");
    clock.step(by);
    assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() > polls));
    clock.until_waiting(1);
}

/// What a session that goes on says as it's asked where it is: its clock
/// stepped a poll at a time, as `polled`, till what's looked for comes.
struct Asked<'a> {
    fake: &'a FakeRenderer,
    clock: &'a Clock,
    events: &'a mut Receiver<Event>,
}

impl<'a> Asked<'a> {
    fn new(fake: &'a FakeRenderer, clock: &'a Clock, events: &'a mut Receiver<Event>) -> Self {
        Self {
            fake,
            clock,
            events,
        }
    }

    /// The first event `wanted` picks, those before it let go of, polled
    /// for as long as it takes: `None` if they end first.
    fn event(&mut self, mut wanted: impl FnMut(&Event) -> bool) -> Option<Event> {
        loop {
            match self.events.try_recv() {
                Ok(event) if wanted(&event) => return Some(event),
                Ok(_) => {}
                Err(err) if err.is_closed() => return None,
                Err(_) => polled(self.fake, self.clock, POLL),
            }
        }
    }

    fn status(&mut self, wanted: impl Fn(&Status) -> bool) -> Option<Status> {
        match self.event(|event| matches!(event, Event::Status(status) if wanted(status))) {
            Some(Event::Status(status)) => Some(status),
            _ => None,
        }
    }

    fn volume(&mut self, wanted: Volume) -> bool {
        self.event(|event| *event == Event::Volume(wanted))
            .is_some()
    }
}

/// Where it is was heard when it first came there: asked again and there
/// still, it was heard there then.
#[test]
fn a_position_is_heard_when_it_first_comes() {
    let (fake, clock, session, mut events) = stepped(Renderer::Speaker);
    fake.state().position = 12.0;
    polled(&fake, &clock, POLL);
    let heard = status(&mut events, |status| status.position == Some(12.0))
        .and_then(|status| status.position_at)
        .expect("when it was heard");
    assert_eq!(heard, clock.now(), "as it was asked");
    for _ in 0..3 {
        polled(&fake, &clock, POLL);
    }
    assert_eq!(session.status().position_at, Some(heard));
}

/// Where it said it was, it was heard to be halfway between the asking and
/// the answer, however long the answer took.
#[test]
fn where_it_says_it_is_it_was_halfway_between_asking_and_answer() {
    let (fake, clock, _session, mut events) = stepped(Renderer::Tv);
    // Its first events heard, it's asked only where it is.
    let quiet = Volume {
        level: 0.2,
        muted: false,
    };
    assert!(volume(&mut events, quiet));
    {
        let mut state = fake.state();
        state.position = 20.0;
        state.answers_held = true;
    }
    clock.until_waiting(1);
    clock.step(POLL);
    let asked_at = clock.now();
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    let held = fake.state().calls.last().map(|call| call.action.clone());
    assert_eq!(held.as_deref(), Some("GetPositionInfo"));
    let answer_took = Duration::from_millis(200);
    clock.step(answer_took);
    fake.state().answers_held = false;
    let heard = status(&mut events, |status| status.position == Some(20.0))
        .and_then(|status| status.position_at)
        .expect("when it was heard");
    assert_eq!(heard, asked_at + answer_took / 2);
}

/// It's asked where it is every `POLL` of its clock, or as often as asked,
/// and at once when asked, whatever the wait it was in. What it's doing,
/// without events for it, is asked each time; asked often, every third.
#[test]
fn polls_come_as_often_as_asked() {
    let (fake, clock, session, _events) = stepped(Renderer::Speaker);
    let polls = || {
        (
            asked(&fake, "GetPositionInfo"),
            asked(&fake, "GetTransportInfo"),
        )
    };
    let asked_now = |every| {
        clock.until_waiting(1);
        let polls = asked(&fake, "GetPositionInfo");
        session.poll_every(every);
        assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() > polls));
        clock.until_waiting(1);
    };
    polled(&fake, &clock, POLL);
    polled(&fake, &clock, POLL);
    assert_eq!(polls(), (2, 2));
    asked_now(Some(Duration::from_secs(60)));
    assert_eq!(polls(), (3, 3));
    // Five times as often, for a picture following its sound: the minute
    // not waited for.
    let often = POLL / 5;
    asked_now(Some(often));
    assert_eq!(polls(), (4, 4));
    for _ in 0..6 {
        polled(&fake, &clock, often);
    }
    assert_eq!(polls(), (10, 6), "every third");
    asked_now(None);
    polled(&fake, &clock, POLL);
    assert_eq!(polls(), (12, 8), "each time");
}

#[test]
fn subscriptions_are_renewed_and_ended() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let clock = Clock::stepped(Instant::now());
    let (session, _events) = Session::connect_with_clock(&fake.device(), clock.clone()).unwrap();
    // Halfway through its subscriptions, they're renewed.
    clock.until_waiting(1);
    clock.step(Duration::from_secs(fake.state().subscription) / 2);
    assert!(fake.wait_for(|state| {
        state.subscribers.len() == 2 && state.subscribers.iter().all(|it| it.renewals >= 1)
    }));
    let mut sids: Vec<String> = fake
        .state()
        .subscribers
        .iter()
        .map(|it| it.sid.clone())
        .collect();
    drop(session);
    let mut state = fake.state();
    assert!(state.subscribers.is_empty());
    state.unsubscribed.sort();
    sids.sort();
    assert_eq!(state.unsubscribed, sids);
}

#[test]
fn a_subscription_that_cant_be_renewed_is_made_again() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let clock = Clock::stepped(Instant::now());
    let (_session, _events) = Session::connect_with_clock(&fake.device(), clock.clone()).unwrap();
    let first = fake.state().subscribers[0].sid.clone();
    // As when the renderer restarted and forgot it.
    fake.forget_subscribers();
    clock.until_waiting(1);
    clock.step(Duration::from_secs(fake.state().subscription) / 2);
    assert!(fake.wait_for(|state| {
        state.subscribers.len() == 2 && state.subscribers.iter().all(|it| it.sid != first)
    }));
}

/// Gone once it's asked where it is, unanswered, as often as it takes:
/// each time at once, as being told how often does.
#[test]
fn the_session_ends_when_the_renderer_goes_away() {
    let (mut fake, _clock, session, mut events) = playing(Renderer::Tv);
    fake.go_away();
    for _ in 0..GONE_AFTER {
        session.poll_every(None);
    }
    assert_eq!(ended(&mut events), Some(Ended::Gone));
    assert!(matches!(session.play(), Err(Error::Ended)));
}

/// Its track lagging, only the event tells: it's asked on the next poll,
/// which the event brings at once as it plays again.
#[test]
fn the_session_ends_when_something_else_plays() {
    let (fake, _clock, session, mut events) = playing(Renderer::Tv);
    session.pause().unwrap();
    fake.state().track = Some(film().url);
    fake.play_something_else();
    assert_eq!(ended(&mut events), Some(Ended::Replaced));
}

#[test]
fn the_session_ends_when_something_else_plays_on_a_speaker_asked() {
    let (fake, clock, _session, mut events) = playing(Renderer::Speaker);
    {
        let mut state = fake.state();
        state.uri = SOMETHING_ELSE.into();
    }
    // Found out as it's next asked where it is.
    clock.until_waiting(1);
    clock.step(POLL);
    assert_eq!(ended(&mut events), Some(Ended::Replaced));
}

/// What it played before it was given anything isn't something else, nor
/// is a track that lags what it was given once asked what it plays.
#[test]
fn what_played_before_isnt_taken_for_something_else() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.play_something_else();
    let (_clock, session, mut events) = connected(&fake);
    let before = status(&mut events, |status| {
        status.state == TransportState::Playing
    });
    assert_eq!(before.expect("it plays").url, None, "not given it here");
    // Asked where it is at once, as being told how often does: heard
    // there if the session went on.
    let mut went_on_at = |at: f64| {
        fake.state().position = at;
        session.poll_every(None);
        let heard = wait_for(&mut events, |event| match event {
            Event::Ended(_) => true,
            Event::Status(status) => status.position == Some(at),
            Event::Volume(_) => false,
        });
        assert!(matches!(heard, Some(Event::Status(_))), "{heard:?}");
    };
    went_on_at(1.0);
    went_on_at(2.0);
    session.load(&film()).unwrap();
    session.play().unwrap();
    // Nor is a track that lags what it was given.
    let lagging = {
        let mut state = fake.state();
        state.track = Some(SOMETHING_ELSE.into());
        state.calls.len()
    };
    session.poll_every(None);
    assert!(
        fake.wait_for(|state| state.calls[lagging..]
            .iter()
            .any(|call| call.action == "GetMediaInfo")),
        "it was asked"
    );
    // Where it is, after it was asked, is heard.
    went_on_at(7.0);
}

#[test]
fn stopping_stops_it_without_news() {
    let (fake, _clock, session, mut events) = playing(Renderer::Tv);
    session.stop();
    let state = fake.state();
    assert_eq!(state.transport, "STOPPED");
    assert_eq!(state.unsubscribed.len(), 2);
    drop(state);
    // Its events end, once it's stopped, without saying how.
    assert_eq!(ended(&mut events), None);
}
