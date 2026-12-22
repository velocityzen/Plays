use std::io::Write;
use std::net::TcpStream;

use network::sync::Watched;

use crate::fake::{FakeRenderer, Kind as Renderer};
use crate::services::Offered;
use crate::tests::playing;

use super::*;

/// Longer than any test runs: what waits this long is woken, or the test
/// never ends.
const LONG: Duration = Duration::from_secs(3600);

#[test]
fn how_long_a_subscription_lasts() {
    assert_eq!(
        subscribed_for(Some("Second-1800")),
        Duration::from_secs(1800)
    );
    assert_eq!(subscribed_for(Some("second-60 ")), Duration::from_secs(60));
    assert_eq!(subscribed_for(Some("infinite")), Duration::from_secs(3600));
    assert_eq!(subscribed_for(Some("Second-x")), SUBSCRIBED);
    assert_eq!(subscribed_for(None), SUBSCRIBED);
    assert_eq!(
        subscribed_for(Some("Second-18446744073709551615")),
        LONGEST_SUBSCRIPTION,
        "an hour at most"
    );
    assert_eq!(
        subscribed_for(Some("Second-0")),
        SHORTEST_SUBSCRIPTION,
        "not renewed on every poll"
    );
}

#[test]
fn a_callback_says_no_zone() {
    assert_eq!(
        callback("[fe80::1c:2%7]:4004".parse().unwrap(), "t"),
        "http://[fe80::1c:2]:4004/t"
    );
    assert_eq!(
        callback("192.0.2.1:4004".parse().unwrap(), "t"),
        "http://192.0.2.1:4004/t"
    );
}

#[test]
fn tokens_differ() {
    assert_ne!(token(), token());
}

/// A session with `fake`, its events to come under `token`, that nothing
/// listens to nor polls.
fn unpolled(fake: &FakeRenderer, token: &str) -> (Arc<Inner>, Receiver<Event>) {
    let (events, heard) = network::events::events();
    let inner = Inner {
        device: fake.device(),
        state: Mutex::default(),
        events,
        callback: format!("http://127.0.0.1:1/{token}"),
        ended: AtomicBool::new(false),
        poll_every: AtomicU64::new(POLL.as_millis() as u64),
        polling: Mutex::default(),
        clock: Clock::system(),
    };
    (Arc::new(inner), heard)
}

/// What an event said, that's to be asked about, is still to be once the
/// renderer didn't answer.
#[test]
fn an_event_is_asked_about_till_that_is_answered() {
    let mut fake = FakeRenderer::start(Renderer::Tv);
    let (inner, _events) = unpolled(&fake, &token());
    let stopped = Some(TransportState::Stopped);
    {
        let mut state = inner.state();
        state.asked = true;
        state.doubted.clone_from(&stopped);
    }
    fake.go_away();
    assert!(inner.poll(0).is_err());
    assert_eq!(inner.state().doubted, stopped);
}

/// An answer isn't taken where an event came since it was asked, as that
/// may be newer: what it does is asked again, at once.
#[test]
fn an_answer_an_event_came_before_is_asked_again_at_once() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (inner, _events) = unpolled(&fake, &token());
    let (polling, wake) = clock::channel(&Clock::system());
    *lock(&inner.polling) = Some(polling);
    let told = inner.state().told;
    assert!(!inner.doubts(&TransportState::Stopped));
    let mut state = inner.state();
    assert!(!inner.answered(&mut state, &TransportState::Playing, None, told));
    assert!(state.doubted.is_some());
    assert!(state.asked, "an event till then may be from before");
    assert_eq!(wake.try_recv(), Ok(()));
}

/// Nor where it was told to pause since, and took that: the answer is from
/// before it did, or may be. It's asked again on the next poll, and not at
/// once, as it may be yet to pause.
#[test]
fn an_answer_from_before_it_was_told_to_pause_is_not_taken() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (inner, _events) = unpolled(&fake, &token());
    let (polling, wake) = clock::channel(&Clock::system());
    *lock(&inner.polling) = Some(polling);
    inner.update(|status| {
        status.doing(TransportState::Playing, inner.now());
    });
    let told = inner.state().told;
    inner.took(TransportState::Paused, |_| true);
    let mut state = inner.state();
    assert!(!inner.answered(&mut state, &TransportState::Playing, None, told));
    assert_eq!(state.status.state, TransportState::Paused);
    assert!(state.doubted.is_some(), "asked again");
    assert!(wake.try_recv().is_err(), "on the next poll");
}

/// A session with a renderer that does `before`, polled: once that has
/// answered what it does, `meanwhile` happens, and only then does it answer
/// where it is, 7 seconds in.
fn polled_as(
    before: &str,
    meanwhile: impl FnOnce(&Inner),
) -> (FakeRenderer, Arc<Inner>, clock::Receiver<()>) {
    let fake = FakeRenderer::start(Renderer::Speaker);
    let (inner, _events) = unpolled(&fake, &token());
    let (polling, wake) = clock::channel(&Clock::system());
    *lock(&inner.polling) = Some(polling);
    {
        let mut state = fake.state();
        state.transport = before.into();
        state.position = 7.0;
        state.held_from = Some("GetPositionInfo".into());
    }
    inner.update(|status| {
        status.doing(TransportState::parse(before), inner.now());
    });
    std::thread::scope(|scope| {
        let polling = scope.spawn(|| inner.poll(1));
        assert!(fake.wait_for(|state| state.answers_waiting == 1));
        assert_eq!(fake.state().received("GetTransportInfo").len(), 1);
        meanwhile(&inner);
        fake.state().answers_held = false;
        assert_eq!(polling.join().unwrap().unwrap(), None);
    });
    assert_eq!(inner.state().status.position, Some(7.0), "heard still");
    (fake, inner, wake)
}

/// Told to pause or to play on, which it takes as it's asked where it is,
/// it does that: what it answered just before is from before. It's asked on
/// the next poll whether it does.
#[test]
fn what_it_takes_as_its_asked_where_it_is_stays() {
    for (before, told, then) in [
        ("PLAYING", TransportState::Paused, "PAUSED_PLAYBACK"),
        ("PAUSED_PLAYBACK", TransportState::Transitioning, "PLAYING"),
        // It takes that it's to pause, and plays on.
        ("PLAYING", TransportState::Paused, "PLAYING"),
    ] {
        let (fake, inner, wake) = polled_as(before, |inner| inner.took(told.clone(), |_| true));
        assert_eq!(inner.state().status.state, told, "{before}");
        assert!(wake.try_recv().is_err(), "it may be yet to do it");
        fake.state().transport = then.into();
        assert_eq!(inner.poll(1).unwrap(), None);
        let does = inner.state().status.state.clone();
        assert_eq!(does, TransportState::parse(then), "{before}");
    }
}

/// An event that comes as it's asked where it is stays too, as the end of
/// what it played: it's asked again at once, as that may be from before.
#[test]
fn an_event_that_comes_as_its_asked_where_it_is_stays() {
    let stopped = Element::parse(
        "<Event><InstanceID val=\"0\"><TransportState val=\"STOPPED\"/></InstanceID></Event>",
    )
    .unwrap();
    for (then, does) in [
        ("STOPPED", TransportState::Stopped),
        ("PLAYING", TransportState::Playing),
    ] {
        let (fake, inner, wake) = polled_as("PLAYING", |inner| {
            inner.changed(Evented::AvTransport, &stopped);
        });
        assert_eq!(inner.state().status.state, TransportState::Stopped);
        assert_eq!(wake.try_recv(), Ok(()), "asked again at once");
        fake.state().transport = then.into();
        assert_eq!(inner.poll(1).unwrap(), None);
        assert_eq!(inner.state().status.state, does);
    }
}

/// What it answers is what it does, where nothing else was heard as it was
/// asked.
#[test]
fn what_it_answers_is_taken_where_nothing_came_meanwhile() {
    let (fake, inner, wake) = polled_as("PLAYING", |_| {});
    fake.state().transport = "PAUSED_PLAYBACK".into();
    assert_eq!(inner.poll(1).unwrap(), None);
    assert_eq!(inner.state().status.state, TransportState::Paused);
    assert!(inner.state().doubted.is_none(), "nothing to ask about");
    assert!(wake.try_recv().is_err());
}

/// What it was heard doing stays, and isn't doubted, where what it was told
/// changes nothing of that.
#[test]
fn what_it_took_that_changes_nothing_is_no_news() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (inner, _events) = unpolled(&fake, &token());
    inner.update(|status| {
        status.doing(TransportState::Stopped, inner.now());
    });
    inner.took(TransportState::Transitioning, |was| {
        assert_eq!(*was, TransportState::Stopped);
        false
    });
    let state = inner.state();
    assert_eq!(state.status.state, TransportState::Stopped);
    assert_eq!((state.told, state.asked, &state.doubted), (0, false, &None));
}

/// The events listener stops once the session closes, with nothing
/// connecting to it: when the Mac changes network, the address it
/// listens at goes, and nothing can.
#[test]
fn the_events_listener_stops_without_being_woken() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let token = token();
    let (inner, mut heard) = unpolled(&fake, &token);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // An event heard: it's listening.
    let body = fake.state().last_change(Offered::RenderingControl);
    let mut event = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    write!(
        event,
        "NOTIFY /{token}/RenderingControl HTTP/1.1\r\nNT: upnp:event\r\n\
         NTS: upnp:propchange\r\nSID: uuid:x\r\nSEQ: 0\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let closing = Arc::new(Stop::default());
    let listening = {
        let closing = Arc::clone(&closing);
        let renderer = [IpAddr::from([127, 0, 0, 1])];
        thread::spawn(move || listen(&inner, &listener, &renderer, &closing))
    };
    let quiet = Volume {
        level: 0.2,
        muted: false,
    };
    assert_eq!(
        network::events::wait(&mut heard),
        Some(Event::Volume(quiet))
    );
    closing.stop();
    listening.join().unwrap();
}

/// A subscription being renewed as the session ends is ended too, once
/// the renewal's answered, not left to run on.
#[test]
fn a_subscription_being_renewed_as_the_session_ends_is_ended() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().renewals_held = true;
    let clock = Clock::stepped(Instant::now());
    let (session, _events) = Session::connect_by(&fake.device(), clock.clone()).unwrap();
    // Halfway through its subscriptions, they're renewed.
    clock.until_waiting(1);
    clock.step(Duration::from_secs(fake.state().subscription) / 2);
    assert!(fake.wait_for(|state| state.subscribers.iter().any(|it| it.renewals >= 1)));
    let mut sids: Vec<String> = fake
        .state()
        .subscribers
        .iter()
        .map(|it| it.sid.clone())
        .collect();
    // The renewal answered once the session's ending.
    let closing = Arc::clone(&session.closing);
    let ending = thread::spawn(move || drop(session));
    assert!(closing.wait(LONG), "it ends");
    fake.state().renewals_held = false;
    ending.join().unwrap();
    let mut state = fake.state();
    assert!(state.subscribers.is_empty(), "{:?}", state.subscribers);
    state.unsubscribed.sort();
    sids.sort();
    assert_eq!(state.unsubscribed, sids);
}

/// However much it says that isn't read, a few events wait at most, and
/// how the session ended still comes, last.
#[test]
fn how_a_session_ended_comes_last_however_much_waits_unread() {
    let (fake, _clock, mut session, mut events) = playing(Renderer::Tv);
    for percent in 1..=100 {
        fake.state().volume = percent;
        session.volume().unwrap();
    }
    fake.play_something_else();
    // Asked where it is at once, as being told how often does.
    session.poll_every(None);
    // It ends on its polling thread, which is done once it has.
    session.poller.take().unwrap().join().unwrap();
    let heard: Vec<Event> = std::iter::from_fn(|| network::events::wait(&mut events)).collect();
    assert_eq!(heard.last(), Some(&Event::Ended(Ended::Replaced)));
    assert!(
        heard.len() <= network::events::MOST_WAITING + 1,
        "{} waited",
        heard.len()
    );
}

/// Its polling waiting a minute on a clock that's never stepped, it ends
/// at once: what ends it wakes it.
#[test]
fn a_session_ends_at_once_however_long_its_polling_waits() {
    let fake = FakeRenderer::start(Renderer::Speaker);
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let (session, _events) = Session::connect_by(&fake.device(), clock.clone()).unwrap();
    session.poll_every(Some(Duration::from_secs(60)));
    assert!(fake.wait_for(|state| !state.received("GetPositionInfo").is_empty()));
    clock.until_waiting(1);
    drop(session);
    assert_eq!(clock.waiting(), 0, "its polling's done");
    assert_eq!(clock.now(), start, "not stepped");
}

/// A renderer that stops answering, closing each connection unanswered,
/// is gone once so many polls in a row go so: each as its clock's stepped,
/// and not before.
#[test]
fn a_renderer_that_stops_answering_is_gone_after_so_many_polls() {
    let fake = FakeRenderer::start(Renderer::Speaker);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut device = fake.device();
    device.av_transport.control = format!("http://{}/control", listener.local_addr().unwrap());
    let closed = Arc::new(Watched::new(0));
    let closing = {
        let closed = Arc::clone(&closed);
        thread::spawn(move || {
            for stream in listener.incoming().take(GONE_AFTER as usize) {
                drop(stream);
                *closed.lock() += 1;
            }
        })
    };
    let clock = Clock::stepped(Instant::now());
    let (_session, mut events) = Session::connect_by(&device, clock.clone()).unwrap();
    for poll in 1..=GONE_AFTER {
        clock.until_waiting(1);
        clock.step(POLL);
        drop(closed.wait_until(|closed| *closed == poll));
    }
    let ended = network::events::wait_for(&mut events, |event| matches!(event, Event::Ended(_)));
    assert_eq!(ended, Some(Event::Ended(Ended::Gone)));
    closing.join().unwrap();
}
