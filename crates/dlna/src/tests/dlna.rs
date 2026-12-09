//! Against the fake renderer: finding it and losing it, what it plays,
//! loading with subtitles, driving it, what it does told by events and by
//! asking, and every way a session ends.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use network::events::Receiver;

use crate::fake::{FakeRenderer, Kind as Renderer, RENDERING_CONTROL, SOMETHING_ELSE};
use crate::http::Url;
use crate::xml::Element;
use crate::*;

/// How long what a renderer does is waited for, as long as a slow machine
/// may take.
const WAIT: Duration = Duration::from_secs(10);

/// The first item `wanted` picks, waited for up to `wait`.
fn wait_for<T>(items: &mut Receiver<T>, wait: Duration, wanted: impl Fn(&T) -> bool) -> Option<T> {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        match items.try_recv() {
            Ok(item) if wanted(&item) => return Some(item),
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    }
    None
}

fn ended(events: &mut Receiver<Event>, wait: Duration) -> Option<Ended> {
    match wait_for(events, wait, |event| matches!(event, Event::Ended(_))) {
        Some(Event::Ended(why)) => Some(why),
        _ => None,
    }
}

fn status(events: &mut Receiver<Event>, wanted: impl Fn(&Status) -> bool) -> Option<Status> {
    match wait_for(
        events,
        WAIT,
        |event| matches!(event, Event::Status(status) if wanted(status)),
    ) {
        Some(Event::Status(status)) => Some(status),
        _ => None,
    }
}

fn volume(events: &mut Receiver<Event>, wanted: Volume) -> bool {
    wait_for(events, WAIT, |event| *event == Event::Volume(wanted)).is_some()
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
        duration: Some(5400.0),
        size: None,
        subtitles: Some(Subtitles {
            url: "http://192.0.2.1:8080/cast/subs.srt".into(),
            mime: "text/srt".into(),
        }),
    }
}

/// A session with `renderer`, playing the film.
fn playing(renderer: Renderer) -> (FakeRenderer, Session, Receiver<Event>) {
    let fake = FakeRenderer::start(renderer);
    let (session, events) = Session::connect(&fake.device()).unwrap();
    session.load(&film()).unwrap();
    session.play().unwrap();
    (fake, session, events)
}

#[test]
fn a_renderer_is_found_by_searching_and_lost_when_it_says_byebye() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (browser, mut found) = Browser::start_at(fake.search_at()).unwrap();
    let Some(Found::Added(device)) = wait_for(&mut found, WAIT, |_| true) else {
        panic!("found")
    };
    assert_eq!(device, fake.device());
    assert_eq!(device.name, "[TV] Fake");
    assert_eq!(browser.devices(), std::slice::from_ref(&device));
    assert!(fake.state().searches >= 1);

    fake.byebye(browser.listening_at().unwrap());
    assert_eq!(
        wait_for(&mut found, WAIT, |_| true),
        Some(Found::Removed(device))
    );
    assert!(browser.devices().is_empty());
}

#[test]
fn a_renderer_over_ipv6_is_found_and_heard_from() {
    let fake = FakeRenderer::start_at(Renderer::Tv, (Ipv6Addr::LOCALHOST, 0).into());
    let (browser, mut found) = Browser::start_at(fake.search_at()).unwrap();
    let Some(Found::Added(device)) = wait_for(&mut found, WAIT, |_| true) else {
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
    assert_eq!(
        wait_for(&mut found, WAIT, |_| true),
        Some(Found::Removed(device.clone()))
    );
    fake.announce(listening);
    assert_eq!(
        wait_for(&mut found, WAIT, |_| true),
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

#[test]
fn a_renderer_is_found_by_its_advert_and_lost_when_its_max_age_runs_out() {
    let fake = FakeRenderer::start(Renderer::Tv);
    {
        let mut state = fake.state();
        state.answers = false;
        state.max_age = 1;
    }
    let (browser, mut found) = Browser::start_at(fake.search_at()).unwrap();
    fake.announce(browser.listening_at().unwrap());
    let Some(Found::Added(device)) = wait_for(&mut found, WAIT, |_| true) else {
        panic!("found by its advert")
    };
    let announced = Instant::now();
    assert_eq!(
        wait_for(&mut found, WAIT, |_| true),
        Some(Found::Removed(device))
    );
    assert!(announced.elapsed() > Duration::from_millis(800));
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
    let (fake, session, _events) = playing(Renderer::Tv);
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
    let (fake, session, _events) = playing(Renderer::Speaker);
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
    let (fake, session, _events) = playing(Renderer::Tv);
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

#[test]
fn events_tell_what_it_does() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (session, mut events) = Session::connect(&fake.device()).unwrap();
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
    // Asking doesn't ask what events tell.
    assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() >= 6));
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
    socket
        .connect_timeout(&to.into(), Duration::from_secs(2))
        .unwrap();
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
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.read_to_end(&mut Vec::new());
}

/// Events come from the renderer alone: one from elsewhere on the network,
/// as anyone there could send, isn't heard.
#[test]
fn an_event_from_elsewhere_is_not_heard() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (_session, mut events) = Session::connect(&fake.device()).unwrap();
    let quiet = Volume {
        level: 0.2,
        muted: false,
    };
    assert!(volume(&mut events, quiet), "asked");
    let (callback, sid, loud) = {
        let mut state = fake.state();
        let subscriber = state
            .subscribers
            .iter()
            .find(|subscriber| subscriber.service == RENDERING_CONTROL)
            .cloned()
            .unwrap();
        state.volume = 90;
        let loud = state.last_change(RENDERING_CONTROL);
        state.volume = 20;
        (subscriber.callback, subscriber.sid, loud)
    };
    let heard = Volume {
        level: 0.9,
        muted: false,
    };

    let Some(elsewhere) = elsewhere_on_the_network() else {
        skipped::skip(
            skipped::Need::Network,
            "no address but this computer's own to send from",
        );
        return;
    };
    notify_from(elsewhere, &callback, &sid, &loud);
    let not_heard = wait_for(&mut events, Duration::from_secs(2), |event| {
        *event == Event::Volume(heard)
    });
    assert!(not_heard.is_none(), "heard from {elsewhere}");
    // The same from the renderer's address is heard.
    notify_from(IpAddr::V4(Ipv4Addr::LOCALHOST), &callback, &sid, &loud);
    assert!(volume(&mut events, heard));
}

#[test]
fn without_events_it_is_asked() {
    let (fake, session, mut events) = playing(Renderer::Speaker);
    assert!(fake.state().subscribers.is_empty());
    assert!(
        status(&mut events, |status| status.state
            == TransportState::Playing)
        .is_some()
    );
    fake.state().position = 30.0;
    assert!(status(&mut events, |status| status.position == Some(30.0)).is_some());
    fake.state().volume = 55;
    assert!(volume(
        &mut events,
        Volume {
            level: 0.55,
            muted: false
        }
    ));
    fake.state().transport = "PAUSED_PLAYBACK".into();
    assert!(status(&mut events, |status| status.state == TransportState::Paused).is_some());
    drop(session);
}

/// A speaker that starts playing somewhere else while it's asked what it
/// does and where it is, whichever answer that comes after, is said to
/// play there, and never where it was.
#[test]
fn starting_between_two_questions_is_heard_where_it_starts() {
    for after in ["GetTransportInfo", "GetPositionInfo"] {
        let fake = FakeRenderer::start(Renderer::Speaker);
        let (session, mut events) = Session::connect(&fake.device()).unwrap();
        session.load(&film()).unwrap();
        fake.state().plays_after = Some((after.into(), 30.0));
        let playing = status(&mut events, |status| {
            status.state == TransportState::Playing
        });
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
            let fake = FakeRenderer::start(renderer);
            let (session, mut events) = Session::connect(&fake.device()).unwrap();
            if renderer == Renderer::Tv {
                session.poll_every(Some(Duration::from_secs(60)));
            }
            session.load(&film()).unwrap();
            let heard_since = |status: &Status| status.position_at >= status.state_at;
            let stopped = status(&mut events, |status| {
                status.state == TransportState::Stopped && heard_since(status)
            });
            assert_eq!(stopped.and_then(|status| status.position), Some(0.0));
            fake.state().plays_after = Some(("Play".into(), at));
            session.play().unwrap();
            // A speaker is asked what it does, then where: both come at once.
            let asked = renderer == Renderer::Speaker;
            let playing = status(&mut events, |status| {
                status.state == TransportState::Playing && (asked || heard_since(status))
            })
            .expect("playing");
            assert!(heard_since(&playing), "{renderer:?} heard where it plays");
            assert_eq!(playing.position, Some(at), "{renderer:?} starting at {at}");
            let stopping = Instant::now();
            drop(session);
            assert!(
                stopping.elapsed() < Duration::from_secs(5),
                "stopped at once"
            );
        }
    }
}

/// A TV that takes subscriptions but whose events never come, as when a
/// firewall stops them, is asked what it does instead.
#[test]
fn a_tv_whose_events_never_come_is_asked() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().silent = true;
    let (session, mut events) = Session::connect(&fake.device()).unwrap();
    assert_eq!(fake.state().subscribers.len(), 2, "subscribed");
    session.load(&film()).unwrap();
    session.play().unwrap();
    assert!(
        status(&mut events, |status| status.state
            == TransportState::Playing)
        .is_some()
    );
    fake.state().transport = "PAUSED_PLAYBACK".into();
    assert!(status(&mut events, |status| status.state == TransportState::Paused).is_some());
    fake.state().volume = 55;
    assert!(volume(
        &mut events,
        Volume {
            level: 0.55,
            muted: false
        }
    ));
    fake.finish();
    assert!(
        status(&mut events, |status| status.state
            == TransportState::Stopped)
        .is_some()
    );
}

#[test]
fn a_position_is_heard_when_it_first_comes_and_polls_can_come_often() {
    let (fake, session, mut events) = playing(Renderer::Speaker);
    let asked = |fake: &FakeRenderer| fake.state().received("GetPositionInfo").len();
    let before = Instant::now();
    fake.state().position = 12.0;
    let heard = status(&mut events, |status| status.position == Some(12.0))
        .and_then(|status| status.position_at)
        .expect("when it was heard");
    assert!(heard >= before);
    // Asked again, it's still where it was: heard there first, then.
    let polls = asked(&fake);
    assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() >= polls + 3));
    assert_eq!(session.status().position_at, Some(heard));

    // Where it said it was, halfway between the asking and the answer:
    // after it got the question, and, asked last, half an answer before
    // the status comes.
    let answer_after = Duration::from_millis(200);
    let calls = {
        let mut state = fake.state();
        state.answer_after = answer_after;
        state.position = 20.0;
        state.calls.len()
    };
    let heard = status(&mut events, |status| status.position == Some(20.0))
        .and_then(|status| status.position_at)
        .expect("when it was heard");
    let since = heard.elapsed();
    let asked_at = fake.state().calls[calls..]
        .iter()
        .find(|call| call.action == "GetPositionInfo")
        .map(|call| call.at)
        .expect("asked where it is");
    assert!(heard > asked_at, "heard when it was asked");
    assert!(
        since >= answer_after * 2 / 5,
        "heard {since:?} ago, not when the answer came"
    );
    fake.state().answer_after = Duration::ZERO;

    // Asked now, whatever the wait it was in, then as often as asked: here
    // five times as often, for a picture following its sound. However long
    // a poll takes here, they're closer together by at least half the wait
    // that saves: the middle of ten's nine gaps, which a stall or two of
    // the machine's, lengthening one, doesn't move.
    let ten_polls = || {
        let (polls, start) = (asked(&fake), Instant::now());
        assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() >= polls + 10));
        let took = start.elapsed();
        let state = fake.state();
        let at: Vec<Instant> = state.received("GetPositionInfo")[polls..polls + 10]
            .iter()
            .map(|call| call.at)
            .collect();
        let mut gaps: Vec<Duration> = at.windows(2).map(|two| two[1] - two[0]).collect();
        gaps.sort();
        (gaps[gaps.len() / 2], took)
    };
    let (usually, _) = ten_polls();
    let polls = asked(&fake);
    session.poll_every(Some(Duration::from_secs(60)));
    assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() > polls));
    let often = Duration::from_millis(10);
    session.poll_every(Some(often));
    let (apart, polled) = ten_polls();
    assert!(
        apart + (crate::session::POLL - often) / 2 < usually,
        "polls {apart:?} apart, {usually:?} usually"
    );
    // What it's doing, without events for it, every third poll so often.
    let (polls, states) = {
        let state = fake.state();
        let states = state.received("GetTransportInfo").len();
        (state.received("GetPositionInfo").len(), states)
    };
    // Thirty take three times as long as ten did on this machine, given
    // twice that, as GitHub's virtual M1 took more than two seconds.
    let thirty = (polled * 6).max(Duration::from_secs(10));
    assert!(fake.wait_up_to(thirty, |state| {
        state.received("GetPositionInfo").len() >= polls + 30
    }));
    let (polls, states) = {
        let state = fake.state();
        (
            state.received("GetPositionInfo").len() - polls,
            state.received("GetTransportInfo").len() - states,
        )
    };
    // A third, either way, and a poll either side that its counts were
    // taken in the middle of, between what it's doing and where it is.
    assert!(
        (polls / 3 - 1..=polls / 3 + 2).contains(&states),
        "{states} of {polls}"
    );
    // Each poll at the usual rate.
    session.poll_every(None);
    let (polls, states) = {
        let state = fake.state();
        let states = state.received("GetTransportInfo").len();
        (state.received("GetPositionInfo").len(), states)
    };
    assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() >= polls + 4));
    let state = fake.state();
    let states = state.received("GetTransportInfo").len() - states;
    let polls = state.received("GetPositionInfo").len() - polls;
    assert!(
        (polls - 1..=polls + 1).contains(&states),
        "{states} of {polls}"
    );
    drop(state);
    drop(session);
}

#[test]
fn subscriptions_are_renewed_and_ended() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().subscription = 1;
    let (session, _events) = Session::connect(&fake.device()).unwrap();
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

/// A subscription being renewed as the session ends is ended too, once
/// the renewal's answered, not left to run on.
#[test]
fn a_subscription_being_renewed_as_the_session_ends_is_ended() {
    let fake = FakeRenderer::start(Renderer::Tv);
    {
        let mut state = fake.state();
        state.subscription = 1;
        state.renew_after = Duration::from_millis(500);
    }
    let (session, _events) = Session::connect(&fake.device()).unwrap();
    assert!(fake.wait_for(|state| state.subscribers.iter().any(|it| it.renewals >= 1)));
    let sids: Vec<String> = fake
        .state()
        .subscribers
        .iter()
        .map(|it| it.sid.clone())
        .collect();
    drop(session);
    let mut state = fake.state();
    assert!(state.subscribers.is_empty(), "{:?}", state.subscribers);
    state.unsubscribed.sort();
    assert_eq!(state.unsubscribed, sids);
}

#[test]
fn a_subscription_that_cant_be_renewed_is_made_again() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().subscription = 1;
    let (_session, _events) = Session::connect(&fake.device()).unwrap();
    let first = fake.state().subscribers[0].sid.clone();
    // As when the renderer restarted and forgot it.
    fake.state().subscribers.clear();
    assert!(fake.wait_for(|state| {
        state.subscribers.len() == 2 && state.subscribers.iter().all(|it| it.sid != first)
    }));
}

#[test]
fn the_session_ends_when_the_renderer_goes_away() {
    let (mut fake, session, mut events) = playing(Renderer::Tv);
    fake.go_away();
    assert_eq!(
        ended(&mut events, Duration::from_secs(5)),
        Some(Ended::Gone)
    );
    assert!(matches!(session.play(), Err(Error::Ended)));
}

#[test]
fn the_session_ends_when_something_else_plays() {
    let (fake, _session, mut events) = playing(Renderer::Tv);
    // Its track lags, so only the event tells.
    fake.state().track = Some(film().url);
    fake.play_something_else();
    assert_eq!(
        ended(&mut events, Duration::from_secs(5)),
        Some(Ended::Replaced)
    );
}

#[test]
fn the_session_ends_when_something_else_plays_on_a_speaker_asked() {
    let (fake, _session, mut events) = playing(Renderer::Speaker);
    {
        let mut state = fake.state();
        state.uri = SOMETHING_ELSE.into();
    }
    assert_eq!(
        ended(&mut events, Duration::from_secs(5)),
        Some(Ended::Replaced)
    );
}

#[test]
fn what_played_before_isnt_taken_for_something_else() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.play_something_else();
    let (session, mut events) = Session::connect(&fake.device()).unwrap();
    assert!(
        status(&mut events, |status| status.state
            == TransportState::Playing)
        .is_some()
    );
    assert!(fake.wait_for(|state| state.received("GetPositionInfo").len() >= 2));
    session.load(&film()).unwrap();
    session.play().unwrap();
    // Nor is a track that lags what it was given.
    fake.state().track = Some(SOMETHING_ELSE.into());
    assert_eq!(ended(&mut events, Duration::from_millis(300)), None);
    assert!(
        !fake.state().received("GetMediaInfo").is_empty(),
        "it was asked"
    );
}

#[test]
fn stopping_stops_it_without_news() {
    let (fake, session, mut events) = playing(Renderer::Tv);
    session.stop();
    let state = fake.state();
    assert_eq!(state.transport, "STOPPED");
    assert_eq!(state.unsubscribed.len(), 2);
    drop(state);
    assert_eq!(ended(&mut events, Duration::from_millis(200)), None);
}

/// However much it says that isn't read, a few events wait at most, and
/// how the session ended still comes, last.
#[test]
fn how_a_session_ended_comes_last_however_much_waits_unread() {
    let (fake, session, mut events) = playing(Renderer::Tv);
    for percent in 1..=100 {
        fake.state().volume = percent;
        session.volume().unwrap();
    }
    fake.play_something_else();
    let deadline = Instant::now() + WAIT;
    while !matches!(session.position(), Err(Error::Ended)) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let mut heard = Vec::new();
    while !matches!(heard.last(), Some(Event::Ended(_))) && Instant::now() < deadline {
        match events.try_recv() {
            Ok(event) => heard.push(event),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
    assert_eq!(heard.last(), Some(&Event::Ended(Ended::Replaced)));
    assert!(
        heard.len() <= network::events::MOST_WAITING + 1,
        "{} waited",
        heard.len()
    );
}
