use std::io::{Read, Write};
use std::net::TcpStream;

use network::events::wait;

use crate::fake::{FakeRenderer, Kind as Renderer};
use crate::services::Offered;
use crate::tests::{playing, polled_while};

use super::*;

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

/// An event of what it does, that says `does`.
fn says(does: &str) -> Notice {
    let change = format!(
        "<Event><InstanceID val=\"0\"><TransportState val=\"{does}\"/></InstanceID></Event>"
    );
    let change = Element::parse(&change).unwrap();
    Notice::Changed(Evented::AvTransport, Instant::now(), change)
}

/// A session with `device` that nothing sends events to but the test.
fn unheard(device: Device) -> Session {
    let clock = Clock::stepped(Instant::now());
    Session::unsubscribed(device, clock, "http://127.0.0.1:1/t".into())
}

/// As if it was heard to do `does`, now.
fn doing(session: &mut Session, does: TransportState) {
    let now = session.clock.now();
    session.kept.update(|status| {
        status.doing(does, now);
    });
}

/// What an event said, that's to be asked about, is still to be once the
/// renderer didn't answer.
#[test]
fn an_event_is_asked_about_till_that_is_answered() {
    let mut fake = FakeRenderer::start(Renderer::Tv);
    let mut session = unheard(fake.device());
    let stopped = Some(TransportState::Stopped);
    session.kept.asked = true;
    session.kept.doubted.clone_from(&stopped);
    fake.go_away();
    session.poll();
    assert_eq!(session.unanswered, 1);
    assert_eq!(session.kept.doubted, stopped);
}

/// One that refuses to say where it is does what it says all the same, once
/// it was asked; one that doesn't answer may yet say.
#[test]
fn one_that_refuses_to_say_where_it_is_plays_all_the_same() {
    let mut fake = FakeRenderer::start(Renderer::Speaker);
    fake.state().refuse.push(("GetPositionInfo".into(), 501));
    let mut session = unheard(fake.device());
    let plays = |session: &Session| {
        let status = session.status();
        (
            status.state == TransportState::Playing,
            status.placed_since_state(),
        )
    };
    fake.state().transport = "PLAYING".into();
    session.poll();
    assert_eq!(plays(&session), (true, true));
    assert_eq!(session.unanswered, 0);

    doing(&mut session, TransportState::Stopped);
    session.clock.step(Duration::from_millis(1));
    doing(&mut session, TransportState::Playing);
    fake.go_away();
    session.poll();
    assert_eq!(plays(&session), (true, false), "it didn't answer");
    assert_eq!(session.unanswered, 1);
}

/// One that starts to play somewhere else just as it answers where it is,
/// and says so by event before that answer is here, isn't left playing where
/// it was, however late the answer comes: it's asked again at once.
#[test]
fn where_it_was_before_it_played_isnt_where_it_plays() {
    let (fake, clock, mut session) = playing(Renderer::Tv);
    session.pause().unwrap();
    // Taken in, and asked of.
    fake.turn_volume(30);
    session.poll();
    fake.state().position = 7.0;
    polled_while(&fake, &mut session, "GetPositionInfo", || {
        clock.step(Duration::from_millis(1));
        fake.play_again();
        fake.state().position = 30.0;
        clock.step(Duration::from_millis(200));
    });
    let status = session.status();
    assert_eq!(status.state, TransportState::Playing);
    assert_eq!(status.position, Some(30.0));
    assert!(status.placed_since_state(), "{status:?}");
}

/// Given something again, what it answers next says nothing of its events:
/// those that come may be from before.
#[test]
fn events_may_be_from_before_it_was_given_something_again() {
    let now = Instant::now();
    for (before, meanwhile) in [
        ("PLAYING", TransportState::Transitioning),
        ("TRANSITIONING", TransportState::Transitioning),
        ("STOPPED", TransportState::Stopped),
    ] {
        let mut kept = Kept::default();
        kept.update(|status| {
            status.doing(TransportState::parse(before), now);
        });
        for then in [before, "PLAYING"] {
            kept.given_again(now);
            assert_eq!(kept.status.state, meanwhile, "{before}");
            answers(&mut kept, &TransportState::parse(then), now);
            assert_eq!(kept.status.state, TransportState::parse(then), "{before}");
            assert!(kept.asked, "its events may be from before");
            kept.update(|status| {
                status.doing(TransportState::parse(before), now);
            });
        }
    }
}

/// It answers that it `does` that, and not where, as it's polled.
fn answers(kept: &mut Kept, does: &TransportState, now: Instant) {
    let doubted = kept.doubted.take();
    let nowhere = Position {
        track_uri: None,
        position: None,
        duration: None,
    };
    kept.answered(doubted.as_ref(), Some((does.clone(), now)), (nowhere, now));
}

/// An event that it plays is waited for only so long: one that never got to
/// play isn't taken to have one yet to come.
#[test]
fn that_it_plays_is_yet_to_be_said_only_so_long() {
    let told = Instant::now();
    let mut kept = Kept::default();
    kept.tells_to_play(told);
    kept.tells(told + EVENT_WITHIN - Duration::from_millis(1));
    assert_eq!(
        (kept.plays_before, kept.told_to_play),
        (1, Told::Past(told))
    );
    kept.tells(told + EVENT_WITHIN);
    assert_eq!(
        (kept.plays_before, kept.told_to_play),
        (0, Told::Past(told))
    );
}

/// What a TV is told, does by itself, and says of that.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Load,
    Play,
    Pause,
    /// It's paused from its remote.
    PauseThere,
    /// A slow one gets to play.
    Start,
    /// It plays to the end.
    Finish,
    /// The first event that's yet to come does.
    Say,
    /// It's asked what it does.
    Ask,
}

/// What's known of a TV that does as its steps say, and what's heard of it.
struct Steps {
    kept: Kept,
    now: Instant,
    does: TransportState,
    /// What its events yet to come say it does.
    to_say: VecDeque<TransportState>,
    /// Slow, it was told to play, and is yet to.
    starting: bool,
    /// It was given something else before it got to play, so it's never
    /// said to.
    skipped: bool,
    /// What it was given last is over.
    over: bool,
    told_to_play: bool,
    /// It was heard to play what it was given last, and to stop then.
    played: bool,
    ended: bool,
}

impl Steps {
    fn does(&mut self, now: TransportState) {
        if self.does != now {
            self.does = now.clone();
            self.to_say.push_back(now);
        }
    }

    fn heard(&mut self) {
        while let Some(event) = self.kept.news.pop_front() {
            let Event::Status(status) = event else {
                continue;
            };
            match status.state {
                TransportState::Playing => (self.played, self.ended) = (true, false),
                TransportState::Stopped => self.ended = self.played,
                _ => {}
            }
        }
    }

    /// As it's polled.
    fn ask(&mut self) {
        answers(&mut self.kept, &self.does, self.now);
    }

    /// As an event of its is taken in, and it's asked of what that said.
    fn say(&mut self) {
        let Some(said) = self.to_say.pop_front() else {
            return;
        };
        if self.kept.doubts(&said, false) {
            return self.ask();
        }
        let now = self.now;
        self.kept.update(|status| {
            status.doing(said, now);
        });
    }

    /// Take `step`: whether it can.
    fn take(&mut self, step: Step, slow: bool) -> bool {
        let playing = self.does == TransportState::Playing;
        let can = match step {
            Step::Load | Step::Ask => true,
            Step::Play => !playing && !self.starting && !self.over,
            Step::Pause | Step::PauseThere | Step::Finish => playing,
            Step::Start => self.starting,
            Step::Say => !self.to_say.is_empty(),
        };
        if !can {
            return false;
        }
        match step {
            Step::Load => {
                self.does(TransportState::Stopped);
                self.kept.loaded.push(String::new());
                if self.kept.loaded.len() > 1 {
                    self.kept.given_again(self.now);
                }
                self.heard();
                self.skipped |= std::mem::take(&mut self.starting);
                (self.over, self.told_to_play) = (false, false);
                (self.played, self.ended) = (false, false);
            }
            Step::Play => {
                self.kept.tells_to_play(self.now);
                self.starting = slow && self.does != TransportState::Paused;
                if !self.starting {
                    self.does(TransportState::Playing);
                }
                if self.kept.status.state == TransportState::Paused {
                    self.kept.took(TransportState::Transitioning, self.now);
                }
                self.told_to_play = true;
            }
            Step::Pause => {
                self.does(TransportState::Paused);
                self.kept.tells(self.now);
                if self.kept.status.state != TransportState::Paused {
                    self.kept.took(TransportState::Paused, self.now);
                }
                self.heard();
                // It took that, so it played.
                self.played |= self.told_to_play;
            }
            Step::PauseThere => self.does(TransportState::Paused),
            Step::Start => {
                self.starting = false;
                self.does(TransportState::Playing);
            }
            Step::Finish => {
                self.over = true;
                self.does(TransportState::Stopped);
            }
            Step::Say => self.say(),
            Step::Ask => self.ask(),
        }
        self.heard();
        true
    }
}

/// However late its events come, and in whatever order it's told, does and
/// says things, a TV is heard at the end of what it was given last only once
/// it's there, and then always is. But where it was given something else
/// before it got to play, that it plays may be of either: it's not said to
/// be at an end that it may not be at.
#[test]
fn in_every_order_it_is_heard_to_end_as_it_does() {
    let now = Instant::now();
    let each = [
        Step::Load,
        Step::Play,
        Step::Pause,
        Step::PauseThere,
        Step::Start,
        Step::Finish,
        Step::Say,
        Step::Ask,
    ];
    for slow in [false, true] {
        let mut orders = vec![vec![Step::Load]];
        let mut ends = 0;
        while let Some(order) = orders.pop() {
            let mut tv = Steps {
                kept: Kept::default(),
                now,
                does: TransportState::NoMedia,
                to_say: VecDeque::new(),
                starting: false,
                skipped: false,
                over: false,
                told_to_play: false,
                played: false,
                ended: false,
            };
            let can = order.iter().all(|step| {
                let can = tv.take(*step, slow);
                assert!(tv.over || !tv.ended, "no end yet: {order:?}");
                can
            });
            if !can {
                continue;
            }
            if order.len() < 8 {
                orders.extend(each.map(|step| [order.as_slice(), &[step]].concat()));
            }
            while tv.take(Step::Say, slow) {
                assert!(tv.over || !tv.ended, "no end yet, all said: {order:?}");
            }
            assert!(tv.ended || !tv.over || tv.skipped, "at its end: {order:?}");
            ends += u32::from(tv.ended);
        }
        assert!(ends > 0);
    }
}

/// It's paused already, or never played: that it took what it was told is no
/// news then, and isn't doubted.
#[test]
fn what_it_took_that_changes_nothing_is_no_news() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().uri = "http://192.0.2.1:8080/cast/media".into();
    let mut session = unheard(fake.device());
    doing(&mut session, TransportState::Stopped);
    while session.hear().is_some() {}
    session.play().unwrap();
    assert_eq!(session.status().state, TransportState::Stopped);
    assert_eq!((session.kept.asked, &session.kept.doubted), (false, &None));
    doing(&mut session, TransportState::Paused);
    while session.hear().is_some() {}
    session.pause().unwrap();
    assert_eq!(session.hear(), None);
    assert_eq!((session.kept.asked, &session.kept.doubted), (false, &None));
}

/// `session` hears its events, that come to the address given back.
fn hearing(session: &mut Session) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let clock = session.clock.clone();
    let hearing = Hearing::start(listener, &session.callback, vec![at.ip()], clock);
    session.hearing = Some(hearing.unwrap());
    at
}

/// Send `body` to `at` as an event of `of`, as a renderer does: what it
/// answers, once it does.
fn notify(at: SocketAddr, of: &str, body: &str) -> String {
    let mut event = TcpStream::connect(at).unwrap();
    write!(
        event,
        "NOTIFY /t/{of} HTTP/1.1\r\nNT: upnp:event\r\n\
         NTS: upnp:propchange\r\nSID: uuid:x\r\nSEQ: 0\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    event.read_to_string(&mut answer).unwrap();
    answer
}

/// An event is there for the session once the renderer has the answer to it.
/// One of a service it doesn't have isn't, nor is one that says nothing.
#[test]
fn an_event_is_there_once_it_is_answered() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let mut session = unheard(fake.device());
    let at = hearing(&mut session);
    let body = fake.state().last_change(Offered::RenderingControl);
    assert!(notify(at, "ConnectionManager", &body).contains(" 412 "));
    assert!(notify(at, "RenderingControl", "nonsense").contains(" 200 "));
    assert_eq!(session.hear(), None);
    assert!(session.kept.heard.is_empty(), "it's still asked");
    assert!(notify(at, "RenderingControl", &body).contains(" 200 "));
    let quiet = Volume {
        level: 0.2,
        muted: false,
    };
    assert_eq!(session.hear(), Some(Event::Volume(quiet)));
}

/// Whoever waits for what the session tells of is woken as an event comes.
#[test]
fn an_event_wakes_who_waits_for_the_session() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let mut session = unheard(fake.device());
    let at = hearing(&mut session);
    let body = fake.state().last_change(Offered::RenderingControl);
    let sending = thread::spawn(move || notify(at, "RenderingControl", &body));
    assert!(matches!(wait(&mut session), Some(Event::Volume(_))));
    sending.join().unwrap();
}

/// A renderer that sends more than is kept while nobody reads loses none of
/// what it does now: that's asked at once, as if its events said nothing.
#[test]
fn what_more_events_said_than_are_kept_is_asked() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let mut session = unheard(fake.device());
    let at = hearing(&mut session);
    subscribe(&mut session);
    session.kept.take(&says("STOPPED"), session.clock.now());
    let stopped = fake.state().last_change(Offered::AvTransport);
    for _ in 0..=MAX_WAITING {
        assert!(notify(at, "AVTransport", &stopped).contains(" 200 "));
    }
    {
        let mut state = fake.state();
        state.transport = "PLAYING".into();
        state.position = 30.0;
    }
    while session.hear().is_some() {}
    assert_eq!(session.status().state, TransportState::Stopped);
    assert!(session.needs_poll());
    session.poll();
    assert!(!session.needs_poll());
    let status = session.status();
    assert_eq!(status.state, TransportState::Playing);
    assert_eq!(status.position, Some(30.0));
}

/// What's heard once the session is over changes nothing of how it was, and
/// isn't told. It's asked nothing more.
#[test]
fn what_comes_once_a_session_is_over_changes_nothing() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let mut session = unheard(fake.device());
    let at = hearing(&mut session);
    session.kept.end(Ended::Replaced);
    fake.state().transport = "PLAYING".into();
    for (of, service) in [
        ("AVTransport", Offered::AvTransport),
        ("RenderingControl", Offered::RenderingControl),
    ] {
        let body = fake.state().last_change(service);
        notify(at, of, &body);
    }
    session.poll();
    assert_eq!(session.hear(), Some(Event::Ended(Ended::Replaced)));
    assert_eq!(session.hear(), None);
    assert_eq!(*session.status(), Status::default());
    assert!(session.kept.volume.is_none() && session.kept.heard.is_empty());
    assert!(matches!(session.set_muted(true), Err(Error::Ended)));
    assert!(matches!(session.volume(), Err(Error::Ended)));
    assert!(fake.state().calls.is_empty());
}

/// Its end is told once, whatever ends it after.
#[test]
fn a_session_ends_once() {
    let mut kept = Kept::default();
    kept.end(Ended::Gone);
    kept.end(Ended::Replaced);
    assert_eq!(kept.ended, Some(Ended::Gone));
    assert_eq!(kept.news, [Event::Ended(Ended::Gone)]);
}

/// `session` is subscribed to what its renderer says it does.
fn subscribe(session: &mut Session) {
    session.subscriptions.push(Subscription {
        of: Evented::AvTransport,
        sid: "uuid:x".into(),
        renew_at: session.clock.now() + SUBSCRIBED,
        url: Url::parse("http://127.0.0.1:1/").unwrap(),
    });
}

/// What its events say isn't asked, but where nothing hears them any more.
#[test]
fn what_events_say_is_asked_once_nothing_hears_them() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let mut session = unheard(fake.device());
    hearing(&mut session);
    subscribe(&mut session);
    session.kept.take(&says("STOPPED"), session.clock.now());
    session.poll();
    assert!(fake.state().received("GetTransportInfo").is_empty());
    // As when its thread panicked.
    if let Some(hearing) = &session.hearing {
        assert!(hearing.stopper.stop());
    }
    while session.hearing.is_some() {
        thread::yield_now();
        session.catch_up();
    }
    session.poll();
    assert_eq!(fake.state().received("GetTransportInfo").len(), 1);
}

/// However much it says that isn't read, a few events wait at most, the last
/// of them, and how the session ended still comes, last.
#[test]
fn how_a_session_ended_comes_last_however_much_waits_unread() {
    let (fake, _clock, mut session) = playing(Renderer::Tv);
    for percent in 1..=100 {
        fake.state().volume = percent;
        session.volume().unwrap();
    }
    fake.play_something_else();
    session.poll();
    let heard: Vec<Event> = std::iter::from_fn(|| session.hear()).collect();
    assert_eq!(heard.last(), Some(&Event::Ended(Ended::Replaced)));
    assert!(heard.len() <= MAX_WAITING + 1, "{} waited", heard.len());
    let loudest = Volume {
        level: 1.0,
        muted: false,
    };
    assert!(heard.contains(&Event::Volume(loudest)), "the last");
}

/// A renderer that stops answering, closing each connection unanswered,
/// is gone once so many polls in a row go so, and not before.
#[test]
fn a_renderer_that_stops_answering_is_gone_after_so_many_polls() {
    let fake = FakeRenderer::start(Renderer::Speaker);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut device = fake.device();
    let control = device.av_transport.control.clone();
    let mut silent = device.clone();
    silent.av_transport.control = format!("http://{}/control", listener.local_addr().unwrap());
    let closing = thread::spawn(move || {
        for stream in listener.incoming().take(2 * GONE_AFTER as usize - 1) {
            drop(stream);
        }
    });
    let mut session = Session::connect_with_clock(&silent, Clock::system()).unwrap();
    for _ in 1..GONE_AFTER {
        session.poll();
    }
    assert_eq!(session.kept.ended, None);
    // It answers once: they aren't in a row.
    device.av_transport.control = control;
    session.device = device;
    session.poll();
    session.device = silent;
    for _ in 1..GONE_AFTER {
        session.poll();
        assert_eq!(session.kept.ended, None);
    }
    session.poll();
    assert_eq!(session.kept.ended, Some(Ended::Gone));
    closing.join().unwrap();
}
