use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread;

use network::sync::Watched;

use crate::fake::{FakeRenderer, Kind as Renderer};
use crate::services::Offered;
use crate::tests::playing;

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

/// A session with `fake`, its events to come under `token`, that nothing
/// listens to nor polls.
fn unpolled(fake: &FakeRenderer, token: &str) -> (Arc<Inner>, Receiver<Event>) {
    unpolled_of(fake.device(), token)
}

/// As `unpolled`, with the renderer that `device` is.
fn unpolled_of(device: Device, token: &str) -> (Arc<Inner>, Receiver<Event>) {
    unpolled_by(device, token, Clock::system())
}

/// As `unpolled_of`, by `clock`.
fn unpolled_by(device: Device, token: &str, clock: Clock) -> (Arc<Inner>, Receiver<Event>) {
    let (events, heard) = network::events::events();
    let inner = Inner {
        device,
        state: Mutex::default(),
        events,
        callback: format!("http://127.0.0.1:1/{token}"),
        polling: Mutex::default(),
        clock,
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
    assert!(!inner.state().doubts(&TransportState::Stopped, false));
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

/// A session with a renderer that does `before`, polled, its clock
/// stepped: once that has answered what it does, `meanwhile` happens, and
/// only then does it answer where it is, 7 seconds in.
fn polled_as(
    before: &str,
    meanwhile: impl FnOnce(&Inner),
) -> (FakeRenderer, Arc<Inner>, clock::Receiver<()>) {
    let polled = polled_in(before, "", meanwhile);
    let position = polled.1.state().status.position;
    assert_eq!(position, Some(7.0), "heard still");
    polled
}

/// As `polled_as`, playing `url`.
fn polled_in(
    before: &str,
    url: &str,
    meanwhile: impl FnOnce(&Inner),
) -> (FakeRenderer, Arc<Inner>, clock::Receiver<()>) {
    let fake = FakeRenderer::start(Renderer::Speaker);
    let clock = Clock::stepped(Instant::now());
    let (polling, wake) = clock::channel(&clock);
    let (inner, _events) = unpolled_by(fake.device(), &token(), clock);
    *lock(&inner.polling) = Some(polling);
    {
        let mut state = fake.state();
        state.transport = before.into();
        state.uri = url.into();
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
    (fake, inner, wake)
}

/// Sent something as it's asked where it is, what it answers may be from
/// before that: none of it is taken, and it's asked again at once, though
/// not till all it's sent is done with.
#[test]
fn where_it_was_as_it_was_sent_something_is_asked_again_at_once() {
    let url = "http://192.0.2.1:8080/cast/media";
    let nothing = |inner: &Inner| {
        let status = inner.state().status.clone();
        assert_eq!(
            (status.position, status.duration, status.url),
            (None, None, None)
        );
    };

    let (fake, inner, wake) = polled_in("PLAYING", url, |inner| {
        inner.state().loaded.push(url.into());
        inner.send(|| ());
    });
    nothing(&inner);
    assert_eq!(wake.try_recv(), Ok(()), "asked again at once");
    assert!(wake.try_recv().is_err(), "and once");

    inner.send(|| {
        assert_eq!(inner.poll(1).unwrap(), None);
        nothing(&inner);
        assert!(wake.try_recv().is_err(), "it's being sent something");
    });
    assert_eq!(wake.try_recv(), Ok(()), "asked again at once");

    fake.state().position = 1.0;
    assert_eq!(inner.poll(1).unwrap(), None);
    let status = inner.state().status.clone();
    assert_eq!(
        (status.position, status.url.as_deref()),
        (Some(1.0), Some(url))
    );
    assert!(wake.try_recv().is_err(), "that's where it is");
}

/// One that refuses to say where it is plays all the same, once it was
/// asked; one that doesn't answer may yet say.
#[test]
fn one_that_refuses_to_say_where_it_is_plays_all_the_same() {
    let mut fake = FakeRenderer::start(Renderer::Speaker);
    let mut device = fake.device();
    // Which takes no such question.
    let refuses = device.rendering_control.as_ref().unwrap().control.clone();
    device.av_transport.control = refuses;
    let (inner, _events) = unpolled_of(device, &token());
    // Asked often, it's asked what it does only now and then.
    inner.state().poll_every = Some(Duration::from_millis(1));
    let plays = || {
        let status = inner.state().status.clone();
        (
            status.state == TransportState::Playing,
            status.placed_since_state(),
        )
    };
    inner.update(|status| {
        status.doing(TransportState::Playing, inner.now());
    });
    assert_eq!(plays(), (true, false), "yet to be asked where");
    assert!(inner.poll(1).is_err_and(|err| !err.is_unreachable()));
    assert_eq!(plays(), (true, true));

    inner.update(|status| {
        status.doing(TransportState::Stopped, inner.now());
        status.doing(TransportState::Playing, inner.now());
    });
    fake.go_away();
    assert!(inner.poll(1).is_err_and(|err| err.is_unreachable()));
    assert_eq!(plays(), (true, false), "it didn't answer");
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

/// One that starts to play somewhere else just as it answered where it is,
/// and says so by event before that answer is here, isn't taken to play
/// where it was, however late the answer comes: it's asked again at once.
#[test]
fn where_it_was_before_it_played_isnt_where_it_plays() {
    let plays = Element::parse(
        "<Event><InstanceID val=\"0\"><TransportState val=\"PLAYING\"/></InstanceID></Event>",
    )
    .unwrap();
    let (fake, inner, wake) = polled_as("PAUSED_PLAYBACK", |inner| {
        inner.clock.step(Duration::from_millis(1));
        inner.changed(&mut inner.state(), Evented::AvTransport, &plays);
        inner.clock.step(Duration::from_millis(200));
    });
    let status = inner.state().status.clone();
    assert_eq!(status.state, TransportState::Playing);
    assert!(!status.placed_since_state(), "{status:?}");
    assert_eq!(wake.try_recv(), Ok(()), "asked again at once");

    {
        let mut state = fake.state();
        state.transport = "PLAYING".into();
        state.position = 30.0;
    }
    assert_eq!(inner.poll(1).unwrap(), None);
    let status = inner.state().status.clone();
    assert_eq!(status.position, Some(30.0));
    assert!(status.placed_since_state(), "{status:?}");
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
            inner.changed(&mut inner.state(), Evented::AvTransport, &stopped);
        });
        assert_eq!(inner.state().status.state, TransportState::Stopped);
        assert_eq!(wake.try_recv(), Ok(()), "asked again at once");
        fake.state().transport = then.into();
        assert_eq!(inner.poll(1).unwrap(), None);
        assert_eq!(inner.state().status.state, does);
    }
}

/// Given something again as it's asked where it is, what it answered just
/// before is of what it had till then: it's asked on the next poll. That it
/// says the same then as before says nothing of its events.
#[test]
fn what_it_did_before_it_was_given_something_again_is_not_taken() {
    for (before, meanwhile) in [
        ("PLAYING", TransportState::Transitioning),
        ("TRANSITIONING", TransportState::Transitioning),
        ("STOPPED", TransportState::Stopped),
    ] {
        let (fake, inner, wake) = polled_as(before, Inner::given_again);
        assert_eq!(inner.state().status.state, meanwhile, "{before}");
        assert!(wake.try_recv().is_err(), "on the next poll");
        for then in [before, "PLAYING"] {
            fake.state().transport = then.into();
            inner.given_again();
            assert_eq!(inner.poll(1).unwrap(), None);
            let does = inner.state().status.state.clone();
            assert_eq!(does, TransportState::parse(then), "{before}");
            assert!(inner.state().asked, "its events may be from before");
        }
    }
}

/// An event that it plays is waited for only so long: one that never got to
/// play isn't taken to have one yet to come.
#[test]
fn that_it_plays_is_yet_to_be_said_only_so_long() {
    let told = Instant::now();
    let mut state = State::default();
    state.tells_to_play(told);
    state.tells(told + EVENT_WITHIN - Duration::from_millis(1));
    assert_eq!(
        (state.plays_before, state.told_to_play),
        (1, Told::Past(told))
    );
    state.tells(told + EVENT_WITHIN);
    assert_eq!(
        (state.plays_before, state.told_to_play),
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

/// A session with a TV that does as its steps say, and what's heard of it.
struct Steps {
    inner: Arc<Inner>,
    events: Receiver<Event>,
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
        while let Ok(event) = self.events.try_recv() {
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
    fn ask(&self) {
        let mut state = self.inner.state();
        let (doubted, told) = (state.doubted.take(), state.told);
        if (self.inner).answered(&mut state, &self.does, doubted.as_ref(), told) {
            let at = self.inner.now();
            self.inner.update_in(&mut state, |status| {
                status.doing(self.does.clone(), at);
            });
        }
    }

    /// As an event of its is taken in, and it's asked of what that said.
    fn say(&mut self) {
        let Some(said) = self.to_say.pop_front() else {
            return;
        };
        if self.inner.state().doubts(&said, false) {
            return self.ask();
        }
        self.inner.update(|status| {
            status.doing(said, self.inner.now());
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
                let given = {
                    let mut state = self.inner.state();
                    state.loaded.push(String::new());
                    state.loaded.len()
                };
                if given > 1 {
                    self.inner.given_again();
                }
                self.heard();
                self.skipped |= std::mem::take(&mut self.starting);
                (self.over, self.told_to_play) = (false, false);
                (self.played, self.ended) = (false, false);
            }
            Step::Play => {
                self.inner.state().tells_to_play(self.inner.now());
                self.starting = slow && self.does != TransportState::Paused;
                if !self.starting {
                    self.does(TransportState::Playing);
                }
                self.inner.took(TransportState::Transitioning, |was| {
                    *was == TransportState::Paused
                });
                self.told_to_play = true;
            }
            Step::Pause => {
                self.does(TransportState::Paused);
                self.inner.state().tells(self.inner.now());
                self.inner
                    .took(TransportState::Paused, |was| *was != TransportState::Paused);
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
    let fake = FakeRenderer::start(Renderer::Tv);
    let device = fake.device();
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
            let (inner, events) = unpolled_of(device.clone(), "");
            let mut tv = Steps {
                inner,
                events,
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

/// `inner`, whose events come under `token`, hears `events`, each of a
/// service, as the renderer sends them one after another, then stops
/// listening.
fn hears(inner: &Arc<Inner>, token: &str, events: &[(&str, String)]) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let (listener, closing) = Listener::new(listener).unwrap();
    let listening = (inner.start_hearing(listener, vec![at.ip()])).unwrap();
    for (of, body) in events {
        let mut event = TcpStream::connect(at).unwrap();
        write!(
            event,
            "NOTIFY /{token}/{of} HTTP/1.1\r\nNT: upnp:event\r\n\
             NTS: upnp:propchange\r\nSID: uuid:x\r\nSEQ: 0\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        // It has it once it's answered, and takes it in before it stops.
        let mut answer = String::new();
        event.read_to_string(&mut answer).unwrap();
        assert!(answer.contains(" 200 "), "{answer}");
    }
    assert!(closing.stop());
    listening.join().unwrap();
}

/// The events listener stops once the session closes, with nothing
/// connecting to it: when the Mac changes network, the address it
/// listens at goes, and nothing can. It heard its events till then.
#[test]
fn the_events_listener_stops_without_being_woken() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let token = token();
    let (inner, mut heard) = unpolled(&fake, &token);
    let body = fake.state().last_change(Offered::RenderingControl);
    hears(&inner, &token, &[("RenderingControl", body)]);
    let quiet = Volume {
        level: 0.2,
        muted: false,
    };
    assert_eq!(heard.try_recv().ok(), Some(Event::Volume(quiet)));
}

/// What's heard, answered or taken once the session is over changes
/// nothing of how it was, and isn't told, whether it ended by itself or by
/// our hand. An answer it waits for as it ends is one of them.
#[test]
fn what_comes_once_a_session_is_over_changes_nothing() {
    for over in [Over::Closed, Over::Ended(Ended::Replaced)] {
        let (fake, inner, _wake) = polled_in("STOPPED", "", |inner| {
            inner.state().over = Some(over);
        });
        let was = inner.state().status.clone();
        assert_eq!(was.position, None, "answered once it was over");
        assert_eq!(was.state, TransportState::Stopped);

        let (inner, mut heard) = unpolled(&fake, "t");
        inner.state().over = Some(over);
        fake.state().transport = "PLAYING".into();
        let events = [
            ("AVTransport", Offered::AvTransport),
            ("RenderingControl", Offered::RenderingControl),
        ]
        .map(|(of, service)| (of, fake.state().last_change(service)));
        hears(&inner, "t", &events);
        inner.took(TransportState::Playing, |_| true);
        inner.given_again();
        inner.update_volume(|volume| volume.level = 1.0);
        let state = inner.state();
        assert_eq!(state.status, Status::default());
        assert!(state.volume.is_none() && state.heard.is_empty());
        assert_eq!((state.told, &state.doubted), (0, &None));
        drop(state);
        assert!(heard.try_recv().is_err(), "nothing told");
        let asked = inner.transport_state(BRIEF);
        assert!(matches!(asked, Err(Error::Ended)), "{asked:?}");
    }
}

/// However its polling ends, the session is over in the same step: told so
/// once, as gone where it panicked. Closed by our hand before, that it
/// ended isn't news.
#[test]
fn a_session_is_over_as_its_polling_is() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let ends = |closed: bool, work: fn() -> Option<Ended>| {
        let (inner, mut heard) = unpolled(&fake, "t");
        inner.state().over = closed.then_some(Over::Closed);
        let over = Arc::clone(&inner);
        let ended = move |ended| over.polled(ended);
        let polling = (inner.state().polls).start("polls".into(), work, ended);
        polling.unwrap().join().unwrap();
        assert!(!inner.state().polls.any());
        let over = inner.state().over;
        (over.is_some(), heard.try_recv().ok())
    };
    let replaced = || Some(Ended::Replaced);
    let panics = || panic!("made to panic");
    let told = |why| (true, Some(Event::Ended(why)));
    assert_eq!(ends(false, replaced), told(Ended::Replaced));
    assert_eq!(ends(false, panics), told(Ended::Gone));
    assert_eq!(ends(true, replaced), (true, None));
    assert_eq!(ends(true, panics), (true, None));
}

/// What its events say isn't asked, but where nothing hears them any more.
#[test]
fn what_events_say_is_asked_once_nothing_hears_them() {
    let fake = FakeRenderer::start(Renderer::Tv);
    let (inner, _heard) = unpolled(&fake, "t");
    let (gate, open) = std::sync::mpsc::channel::<()>();
    let over = Arc::clone(&inner);
    let hearing = {
        let mut state = inner.state();
        state.heard.push(Evented::AvTransport);
        state.subscriptions.push(Subscription {
            of: Evented::AvTransport,
            sid: "uuid:x".into(),
            renew_at: Instant::now(),
            url: Url::parse("http://127.0.0.1:1/").unwrap(),
        });
        let work = move || open.recv().is_ok();
        let ended = move |ended| {
            over.state().hears.end(&ended);
        };
        state.hears.start("hears".into(), work, ended).unwrap()
    };
    assert!(inner.evented(Evented::AvTransport));
    drop(gate);
    hearing.join().unwrap();
    assert!(!inner.evented(Evented::AvTransport));
}

/// A subscription being renewed as the session ends is ended too, once
/// the renewal's answered, not left to run on.
#[test]
fn a_subscription_being_renewed_as_the_session_ends_is_ended() {
    let fake = FakeRenderer::start(Renderer::Tv);
    fake.state().renewals_held = true;
    let clock = Clock::stepped(Instant::now());
    let (session, _events) = Session::connect_with_clock(&fake.device(), clock.clone()).unwrap();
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
    closing.wait_till_stopped();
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
        heard.len() <= network::events::MAX_WAITING + 1,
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
    let (session, _events) = Session::connect_with_clock(&fake.device(), clock.clone()).unwrap();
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
    let (_session, mut events) = Session::connect_with_clock(&device, clock.clone()).unwrap();
    for poll in 1..=GONE_AFTER {
        clock.until_waiting(1);
        clock.step(POLL);
        drop(closed.wait_until(|closed| *closed == poll));
    }
    let ended = network::events::wait_for(&mut events, |event| matches!(event, Event::Ended(_)));
    assert_eq!(ended, Some(Event::Ended(Ended::Gone)));
    closing.join().unwrap();
}
