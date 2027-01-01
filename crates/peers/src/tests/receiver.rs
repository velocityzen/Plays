use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Instant;

use network::{events, lock};
use pairing::tlv8::{Tag, Tlv};
use pairing::{Setup, Verify};

use super::*;
use crate::fake::{Fake, Pairing, Remembered, paired_with};
use crate::message::{Changes, Load, Pick, State, Subtitles};
use crate::sender::{Sender, forget, pair};
use crate::setup::{AFTER_CANCEL, AFTER_LEFT, AUTHENTICATION, LEFT_FREE};
use crate::wire::{Kind, MAX_LINE, expect, keys, write_frame};
use crate::{MAX_WRONG_PINS, Paired};

/// A connection to the receiver at `address` verified as `paired`,
/// sealed, before it's said anything: to say what a sender wouldn't.
pub(crate) struct Raw {
    lines: Lines<Sealed<TcpStream>>,
    writer: Sealed<TcpStream>,
}

impl Raw {
    pub(crate) fn connect(address: SocketAddr, paired: &pairing::Paired) -> Self {
        let mut stream = TcpStream::connect(address).unwrap();
        let mut verify = Verify::new(paired);
        write_frame(&mut stream, Kind::Verify, &verify.m1()).unwrap();
        let m3 = verify
            .m3(&expect(&mut stream, Kind::Verify).unwrap())
            .unwrap();
        write_frame(&mut stream, Kind::Verify, &m3).unwrap();
        let secret = verify
            .m4(&expect(&mut stream, Kind::Verify).unwrap())
            .unwrap();
        let keys = keys(&secret);
        Self {
            lines: Lines::new(Sealed::new(stream.try_clone().unwrap(), keys)),
            writer: Sealed::new(stream, keys),
        }
    }

    /// Say who it is, as a sender does first.
    pub(crate) fn hello(&mut self) {
        self.send(b"{\"id\":0,\"do\":\"hello\",\"name\":\"Raw\",\"version\":\"0\"}\n")
            .unwrap();
        assert_eq!(self.said(), Some(Said::Done { re: 0 }));
    }

    pub(crate) fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writer.write_all(bytes)
    }

    /// What it said next: `None` once the connection ends.
    pub(crate) fn said(&mut self) -> Option<Said> {
        let line = self.lines.next().ok()??;
        Some(serde_json::from_slice(&line).unwrap())
    }

    /// Whether the receiver ends the connection, all it says till then
    /// let go of.
    pub(crate) fn ends(&mut self) -> bool {
        while self.said().is_some() {}
        true
    }
}

/// No senders paired yet.
fn unpaired() -> Arc<Remembered> {
    Arc::default()
}

/// The state of a receiver that no sender asked to pair yet.
fn unasked() -> Arc<Pairing> {
    Arc::default()
}

fn localhost() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
}

#[test]
fn a_sender_pairs_loads_plays_pauses_seeks_and_stops() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    {
        let played = fake.wait_until(|played| played.pin.is_none() && played.paired.len() == 1);
        assert_eq!(played.paired[0].id, paired.id);
    }
    assert_eq!(fake.paired().len(), 1);
    assert_eq!(paired.accessory, fake.receiver().id());

    let (mut sender, mut heard) =
        Sender::connect(&fake.addresses(), &paired, "Den", "1.4.0").unwrap();
    assert_eq!(
        fake.wait_until(|played| played.connected == 1).senders,
        ["Den"]
    );
    let load = Load {
        start: 5.0,
        speed: 1.5,
        subtitles: Some(Subtitles::Stream {
            index: 2,
            forced: true,
        }),
        ..Load::new("http://127.0.0.1:7000/token/film.mkv")
    };
    sender.load(&load).unwrap();
    let status = Status {
        state: State::Playing,
        position: 5.0,
        duration: None,
        speed: 1.5,
    };
    assert_eq!(sender.status().unwrap(), status);
    sender.pause().unwrap();
    assert_eq!(sender.status().unwrap().state, State::Paused);
    sender.seek(42.0).unwrap();
    assert_eq!(sender.status().unwrap().position, 42.0);
    sender.set_speed(2.0).unwrap();
    assert_eq!(sender.status().unwrap().speed, 2.0);
    sender.play().unwrap();
    sender.step(true).unwrap();
    assert_eq!(sender.status().unwrap().state, State::Paused);
    sender.play().unwrap();
    sender.set_volume(0.5, true).unwrap();
    sender.set_tracks(Pick::Default, Pick::Stream(1)).unwrap();
    sender.set_subtitles(None).unwrap();
    let changes = Changes {
        audio_delay: 0.2,
        turns: 1,
        ..Changes::default()
    };
    sender.set_changes(&changes).unwrap();

    fake.tell(&Event::Ended);
    assert_eq!(events::wait(&mut heard), Some(Event::Ended));
    sender.stop();
    let played = fake.wait_until(|played| played.connected == 0);
    assert_eq!(
        played.commands,
        [
            Command::Load(Box::new(load)),
            Command::Pause,
            Command::Seek { time: 42.0 },
            Command::Speed { speed: 2.0 },
            Command::Play,
            Command::Step { forward: true },
            Command::Play,
            Command::Volume {
                volume: 0.5,
                muted: true
            },
            Command::Tracks {
                video: Pick::Default,
                audio: Pick::Stream(1)
            },
            Command::Subtitles { subtitles: None },
            Command::Changes(changes),
            Command::Stop,
        ]
    );
    drop(played);
    assert_eq!(events::wait(&mut heard), None, "stopped here, it's no news");
}

#[test]
fn a_sender_hears_how_its_cast_ended_there() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    for event in [
        Event::Stopped,
        Event::Replaced,
        Event::Failed("it can't play this".into()),
    ] {
        let (mut sender, mut heard) =
            Sender::connect(&fake.addresses(), &paired, "Den", "1").unwrap();
        fake.wait_until(|played| played.connected == 1);
        fake.tell(&event);
        assert_eq!(events::wait(&mut heard).as_ref(), Some(&event));
        assert_eq!(events::wait(&mut heard), None, "the last");
        assert!(matches!(sender.play(), Err(Error::Ended)), "{event:?}");
        fake.wait_until(|played| played.connected == 0);
    }
    let (_sender, mut heard) = Sender::connect(&fake.addresses(), &paired, "Den", "1").unwrap();
    fake.wait_until(|played| played.connected == 1);
    drop(fake);
    assert_eq!(events::wait(&mut heard), Some(Event::Gone));
}

#[test]
fn a_wrong_pin_is_spent_and_the_next_try_shows_another() {
    let fake = Fake::start();
    let pairing = pair(&fake.addresses(), "Den").unwrap();
    let pin = fake.pin();
    assert_eq!(pin.len(), 4);
    let wrong = if pin == "0000" { "0001" } else { "0000" };
    assert!(matches!(
        pairing.finish(wrong),
        Err(Error::Pairing(pairing::Error::WrongPin))
    ));
    assert!(
        fake.wait_until(|played| played.pin.is_none())
            .paired
            .is_empty()
    );
    assert!(fake.paired().is_empty());

    let paired = paired_with(&fake);
    assert_eq!(fake.paired()[0].id, paired.id);
}

/// A status of numbers that JSON hasn't is told with a position of 0, no
/// duration and its own speed, so the sender hears it.
#[test]
fn a_status_of_numbers_json_hasnt_is_told_as_one_it_has() {
    let told = [
        (f64::NAN, Some(f64::INFINITY), f64::NAN),
        (f64::INFINITY, Some(f64::NAN), f64::INFINITY),
        (5.0, Some(f64::NEG_INFINITY), 2.0),
    ];
    let (_receiver, address, heard) = receiving();
    let paired = paired_at(address, &heard);
    let answers = Mutex::new(told.into_iter());
    app(heard, move |asked, _| {
        let (position, duration, speed) = lock(&answers).next().unwrap();
        asked.status(Status {
            state: State::Playing,
            position,
            duration,
            speed,
        });
    });
    let (mut sender, _) = Sender::connect(&[address], &paired, "Den", "1").unwrap();
    for (position, _, speed) in told {
        let expected = Status {
            state: State::Playing,
            position: if position.is_finite() { position } else { 0.0 },
            duration: None,
            speed: if speed.is_finite() { speed } else { 1.0 },
        };
        assert_eq!(sender.status().unwrap(), expected, "{position}");
    }
}

/// What the app tells right after it answers reaches the sender after the
/// answer, which it hears, though what it's told ends the cast.
#[test]
fn what_the_app_tells_after_it_answers_comes_after_the_answer() {
    let (_receiver, address, heard) = receiving();
    let paired = paired_at(address, &heard);
    let failed = Event::Failed("it can't play this".into());
    let told = failed.clone();
    app(heard, move |asked, tells| {
        asked.done();
        tells.tell(&told);
    });
    for _ in 0..20 {
        let (mut sender, mut heard) = Sender::connect(&[address], &paired, "Den", "1").unwrap();
        sender
            .load(&Load::new("http://127.0.0.1:7000/film.mkv"))
            .unwrap();
        assert_eq!(events::wait(&mut heard).as_ref(), Some(&failed));
    }
}

/// Told more than it reads, a sender is let go of: the app doesn't wait for
/// it, as `OUTBOX` lines are taken however large, and then no more. What it
/// asked before has ended.
#[test]
fn a_sender_that_doesnt_read_is_let_go_of_and_not_waited_for() {
    let (receiver, address, heard) = receiving();
    let paired = paired_at(address, &heard);
    let mut raw = Raw::connect(address, &paired);
    raw.hello();
    let mut connection = loop {
        if let Incoming::Connected(connection) = heard.recv().unwrap() {
            break connection;
        }
    };
    // More than the system holds for it by itself.
    let long = Event::Failed("long ".repeat(200_000));
    let told = (0..OUTBOX * 100).take_while(|_| connection.tells.tell(&long));
    let told = told.count();
    assert!((OUTBOX..OUTBOX * 100).contains(&told), "{told}");
    assert!(events::wait(&mut connection.commands).is_none(), "ended");
    assert!(!connection.tells.tell(&Event::Ended));

    // Another connects as before.
    let (mut sender, _heard) = {
        app(heard, |asked, _| asked.done());
        Sender::connect(&[address], &paired, "Den", "1").unwrap()
    };
    sender.play().unwrap();
    drop(receiver);
}

/// An answer the app gives once its time ran out, and the request was
/// refused, isn't written: the sender hears one answer to each request.
#[test]
fn an_answer_given_too_late_is_not_written() {
    let (_receiver, address, heard) = receiving_within(Duration::ZERO);
    let paired = paired_at(address, &heard);
    let (asked_of, asked) = mpsc::channel();
    let (answer_now, answering) = mpsc::channel::<()>();
    let (answered, done) = mpsc::channel();
    let answering = Mutex::new(answering);
    app(heard, move |late, _| {
        asked_of.send(()).unwrap();
        lock(&answering).recv().unwrap();
        late.done();
        answered.send(()).unwrap();
    });
    let mut raw = Raw::connect(address, &paired);
    raw.hello();
    raw.send(b"{\"id\":1,\"do\":\"play\"}\n").unwrap();
    asked.recv().unwrap();
    let refused = Said::Refused {
        re: 1,
        why: "it didn't answer".into(),
    };
    assert_eq!(raw.said(), Some(refused));
    answer_now.send(()).unwrap();
    done.recv().unwrap();
    raw.send(b"{\"id\":2,\"do\":\"dance\"}\n").unwrap();
    assert!(matches!(raw.said(), Some(Said::Refused { re: 2, .. })));
}

/// An answer the app gives too late returns at once, though the refusal
/// the request had instead waits for room, as the sender doesn't read what
/// it's told. The refusal is written once there's room, and alone.
#[test]
fn an_answer_given_too_late_doesnt_wait_for_a_sender_that_doesnt_read() {
    let listener = TcpListener::bind(localhost()).unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    // Room for one line, which nothing writes yet.
    let (lines, outbox) = mpsc::sync_channel(1);
    let writer = Writer {
        lines,
        stream: Arc::new(stream),
    };
    let written = || match outbox.try_recv() {
        Ok(Line::Write(line)) => Some(serde_json::from_slice::<Said>(&line).unwrap()),
        _ => None,
    };
    assert!(writer.say(&Said::Ended));
    let (asks, mut asked) = events::events();
    std::thread::scope(|scope| {
        let answering = scope.spawn(|| answer(&asks, Command::Play, 1, &writer, Duration::ZERO));
        let late = events::wait(&mut asked).unwrap();
        late.answer.answered.wait();
        late.done();
        assert!(!answering.is_finished(), "waits for room");
        assert_eq!(written(), Some(Said::Ended));
        answering.join().unwrap().unwrap();
    });
    let refused = Said::Refused {
        re: 1,
        why: "it didn't answer".into(),
    };
    assert_eq!(written(), Some(refused));
    assert_eq!(written(), None, "one answer");
}

/// Answered as its time runs out, a request has one answer: the app's, or
/// the refusal.
#[test]
fn a_request_answered_as_its_time_runs_out_has_one_answer() {
    let (_receiver, address, heard) = receiving_within(Duration::ZERO);
    let paired = paired_at(address, &heard);
    app(heard, |asked, _| asked.done());
    let mut raw = Raw::connect(address, &paired);
    raw.hello();
    for id in 1..=200 {
        raw.send(format!("{{\"id\":{id},\"do\":\"play\"}}\n").as_bytes())
            .unwrap();
        let said = raw.said();
        assert!(
            matches!(said, Some(Said::Done { re } | Said::Refused { re, .. }) if re == id),
            "{id}: {said:?}"
        );
    }
}

/// Paired with the receiver at `address`, which `heard` hears.
fn paired_at(address: SocketAddr, heard: &mpsc::Receiver<Incoming>) -> Paired {
    let pairing = pair(&[address], "Den").unwrap();
    let (pin, _) = pin_shown(heard);
    pairing.finish(&pin).unwrap()
}

/// The app of the receiver that `heard` hears, on threads of its own:
/// each request is answered by `answer`, which tells the sender what it
/// likes.
fn app(heard: mpsc::Receiver<Incoming>, answer: impl Fn(Asked, &Tells) + Send + Sync + 'static) {
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        while let Ok(incoming) = heard.recv() {
            let Incoming::Connected(mut connection) = incoming else {
                continue;
            };
            let answer = Arc::clone(&answer);
            std::thread::spawn(move || {
                while let Some(asked) = events::wait(&mut connection.commands) {
                    answer(asked, &connection.tells);
                }
            });
        }
    });
}

/// The wrong PIN of a pairing started at `fake`, spent.
fn wrong_pin(fake: &Fake) {
    let pairing = pair(&fake.addresses(), "Den").unwrap();
    let pin = fake.pin();
    let wrong = if pin == "0000" { "0001" } else { "0000" };
    assert!(pairing.finish(wrong).is_err());
    fake.wait_until(|played| played.pin.is_none());
}

/// Wrong PINs, fewer in a row than it takes, leave pairing as it was,
/// and a pairing done starts them over.
#[test]
fn a_pin_right_after_wrong_ones_pairs_and_starts_them_over() {
    let fake = Fake::start();
    for round in 1..=2 {
        for _ in 1..MAX_WRONG_PINS {
            wrong_pin(&fake);
        }
        paired_with(&fake);
        assert_eq!(fake.paired().len(), round);
    }
}

/// After so many wrong PINs in a row, as a guess at one takes, it shows
/// no PIN, and pairs no more, till it's made again.
#[test]
fn after_so_many_wrong_pins_it_pairs_no_more() {
    let fake = Fake::start();
    for _ in 0..MAX_WRONG_PINS {
        wrong_pin(&fake);
    }
    let refused = pair(&fake.addresses(), "Den").map(drop);
    assert!(
        matches!(&refused, Err(Error::Refused(why)) if why.contains("wrong")),
        "{refused:?}"
    );
    assert!(fake.played().pin.is_none(), "a PIN shown");
    assert_eq!(
        fake.pairing().with(|core| core.wrong_pins()),
        MAX_WRONG_PINS
    );
    assert!(fake.paired().is_empty());
}

#[test]
fn one_sender_pairs_at_a_time() {
    let fake = Fake::start();
    let first = pair(&fake.addresses(), "Den").unwrap();
    let pin = fake.pin();
    assert!(matches!(
        pair(&fake.addresses(), "Den"),
        Err(Error::Refused(_))
    ));
    // Refused, the other doesn't spend the PIN.
    let paired = first.finish(&pin).unwrap();
    assert_eq!(fake.paired()[0].id, paired.id);
    // Heard once its PIN's shown no more: the next is another.
    fake.wait_until(|played| played.paired.len() == 1);

    // A sender that goes before it tries takes its PIN with it.
    let gone = pair(&fake.addresses(), "Den").unwrap();
    fake.pin();
    drop(gone);
    fake.wait_until(|played| played.pin.is_none());
    fake.pairing()
        .with(|core| assert_eq!(core.pin(), None, "held"));
    paired_with(&fake);
    assert_eq!(fake.paired().len(), 2);
}

/// Turned down by the user, it ends, and no one is shown a PIN for a while:
/// twice as long after the next, till one pairs.
#[test]
fn a_pairing_turned_down_ends_and_the_next_waits() {
    let clock = Clock::stepped(Instant::now());
    let fake = Fake::start_with_clock(clock.clone());
    assert!(!fake.refuse_pairing(), "none to turn down");
    let waits = |wait: Duration| {
        clock.step(wait - Duration::from_secs(1));
        assert!(refused_for_now(&fake), "{wait:?}");
        clock.step(Duration::from_secs(1));
    };
    turn_down(&fake);
    assert!(fake.paired().is_empty());
    waits(AFTER_CANCEL);
    turn_down(&fake);
    waits(AFTER_CANCEL * 2);
    paired_with(&fake);
    turn_down(&fake);
    waits(AFTER_CANCEL);
    paired_with(&fake);
    assert_eq!(fake.paired().len(), 2);
}

/// Turned down, a sender that says nothing more is let go of at once, and
/// its PIN is shown no more: it isn't left till its time is up. Closed
/// again, the connection is gone already.
#[test]
fn a_sender_turned_down_is_let_go_of_though_it_says_nothing() {
    let fake = Fake::start_with_clock(Clock::stepped(Instant::now()));
    let mut stream = TcpStream::connect(fake.addresses()[0]).unwrap();
    write_frame(&mut stream, Kind::Setup, &Setup::new("").m1()).unwrap();
    expect(&mut stream, Kind::Setup).unwrap();
    fake.pin();
    let now = Instant::now();
    let number = fake.pairing().with(|core| core.refuse(now)).unwrap();
    fake.receiver().close(number);
    assert_eq!(stream.read(&mut [0; 16]).unwrap_or(0), 0, "left open");
    fake.wait_until(|played| played.pin.is_none());
    fake.receiver().close(number);
    assert!(!fake.refuse_pairing(), "refused once");
}

/// Ask to pair with `fake`, which turns it down, its PIN right or not.
fn turn_down(fake: &Fake) {
    let refused = pair(&fake.addresses(), "Den").unwrap();
    let pin = fake.pin();
    assert!(fake.refuse_pairing());
    assert!(refused.finish(&pin).is_err());
    fake.wait_until(|played| played.pin.is_none());
}

/// Whether a sender asking to pair with `fake` is told to try again later,
/// and is shown no PIN.
fn refused_for_now(fake: &Fake) -> bool {
    let asked = pair(&fake.addresses(), "Den").map(drop);
    let shown = fake.played().pin.is_some();
    !shown && matches!(&asked, Err(Error::Refused(why)) if why.contains("later"))
}

/// A sender that asks for a PIN and goes, again and again, waits for the
/// next, longer each time.
#[test]
fn a_sender_that_leaves_its_pins_waits_for_the_next() {
    let clock = Clock::stepped(Instant::now());
    let fake = Fake::start_with_clock(clock.clone());
    let leave = || {
        let asking = pair(&fake.addresses(), "Den").unwrap();
        // Shown on a thread of its own: no PIN before that isn't its end.
        fake.pin();
        drop(asking);
        fake.wait_until(|played| played.pin.is_none());
    };
    for _ in 0..LEFT_FREE {
        leave();
    }
    leave();
    assert!(refused_for_now(&fake));
    clock.step(AFTER_LEFT);
    leave();
    clock.step(AFTER_LEFT);
    assert!(refused_for_now(&fake), "twice as long");
    clock.step(AFTER_LEFT);
    paired_with(&fake);
    // Paired, it's let start over.
    leave();
    paired_with(&fake);
}

#[test]
fn a_sender_not_paired_gets_only_pairing() {
    let identity = crate::identity([9; 32]);
    let stranger = pairing::Paired {
        id: "stranger".into(),
        secret: [3; 32],
        accessory: identity.id().to_owned(),
        accessory_key: identity.public(),
    };
    let (receiver, mut incoming) =
        Receiver::start(identity, unpaired(), unasked(), localhost()).unwrap();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, receiver.port()));
    assert!(matches!(
        Sender::connect(&[address], &stranger, "Stranger", "1"),
        Err(Error::Pairing(pairing::Error::Forgotten(_)))
    ));

    // A request before pairing isn't a pairing message.
    let mut plain = TcpStream::connect(address).unwrap();
    plain.write_all(b"{\"id\":1,\"do\":\"play\"}\n").unwrap();
    assert_eq!(plain.read(&mut [0; 16]).unwrap_or(0), 0, "not let go of");

    // Pair-setup's later steps are of the pairing that showed the PIN.
    let mut stream = TcpStream::connect(address).unwrap();
    write_frame(
        &mut stream,
        Kind::Setup,
        &Tlv::new().byte(Tag::State, 3).encode(),
    )
    .unwrap();
    let m4 = Tlv::decode(&expect(&mut stream, Kind::Setup).unwrap()).unwrap();
    assert_eq!(m4.get(Tag::Error), Some([AUTHENTICATION].as_slice()));
    drop(stream);

    drop(receiver);
    let mut heard = Vec::new();
    while let Some(incoming) = events::wait(&mut incoming) {
        heard.push(format!("{incoming:?}"));
    }
    assert!(heard.is_empty(), "{heard:?}");
}

/// One closed leaves its place to the next.
#[test]
fn only_so_many_connections_of_one_device_are_taken_at_once() {
    let fake = Fake::start();
    let address = fake.addresses()[0];
    let mut open: Vec<TcpStream> = (0..LIMITS.from_one)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    // Taken, it would show a PIN for this.
    let mut one_more = TcpStream::connect(address).unwrap();
    let mut m1 = Vec::new();
    write_frame(&mut m1, Kind::Setup, &pairing::Setup::new("").m1()).unwrap();
    let _ = one_more.write_all(&m1);
    assert_eq!(one_more.read(&mut [0; 16]).unwrap_or(0), 0, "taken");

    let connections = &fake.receiver().shared.connections;
    assert_eq!(connections.open().len(), LIMITS.from_one);

    // What isn't a pairing message has it closed.
    let mut closed = open.pop().unwrap();
    closed.write_all(b"???").unwrap();
    assert_eq!(closed.read(&mut [0; 16]).unwrap_or(0), 0);
    assert_eq!(connections.open().len(), LIMITS.from_one - 1);
    paired_with(&fake);
}

/// However much it says meanwhile: here pair-setup's M3 with no PIN shown,
/// refused each time. A PIN shown leaves it time to type that.
#[test]
fn a_sender_that_stays_unverified_is_let_go_of_in_time() {
    let clock = Clock::stepped(Instant::now());
    let fake = Fake::start_with_clock(clock.clone());
    let mut stream = TcpStream::connect(fake.addresses()[0]).unwrap();
    let mut says = |step: u8| {
        let message = Tlv::new().byte(Tag::State, step).encode();
        write_frame(&mut stream, Kind::Setup, &message).ok()?;
        expect(&mut stream, Kind::Setup).ok()
    };
    let half = UNVERIFIED / 2;
    assert!(says(3).is_some());
    clock.step(half);
    assert!(says(3).is_some(), "in time");
    clock.step(half);
    // The message that it reads as the time is up is its last.
    says(3);
    assert!(says(3).is_none(), "let go of");

    let pairing = pair(&fake.addresses(), "Den").unwrap();
    let pin = fake.pin();
    clock.step(TYPING - Duration::from_secs(1));
    pairing.finish(&pin).unwrap();
    assert_eq!(fake.paired().len(), 1);
}

/// The app has who paired before the sender hears that it did: it may
/// connect at once, though the app has yet to read what happened.
#[test]
fn a_sender_connects_as_soon_as_it_is_paired() {
    let senders = unpaired();
    let kept = Arc::clone(&senders) as Arc<dyn Senders>;
    let (receiver, mut incoming) =
        Receiver::start(crate::identity([5; 32]), kept, unasked(), localhost()).unwrap();
    let address = [SocketAddr::from((Ipv4Addr::LOCALHOST, receiver.port()))];
    let pairing = pair(&address, "Den").unwrap();
    let Some(Incoming::Pin { pin, .. }) = events::wait(&mut incoming) else {
        panic!("no PIN shown");
    };
    let paired = pairing.finish(&pin).unwrap();
    assert_eq!(senders.all().len(), 1);
    let (_sender, mut heard) = Sender::connect(&address, &paired, "Den", "1").unwrap();

    // Forgotten, it's told so, and another's key under its id isn't its.
    assert!(receiver.forget(&paired.id));
    assert_eq!(events::wait(&mut heard), Some(Event::Forgotten));
    senders.keep(
        &Controller {
            id: paired.id.clone(),
            key: [1; 32],
        },
        None,
    );
    assert!(matches!(
        Sender::connect(&address, &paired, "Den", "1"),
        Err(Error::Pairing(pairing::Error::Forgotten(_)))
    ));
}

/// The app's store of senders is called without the app's lock on the
/// pairing, and it has the sender before the sender has its last answer:
/// held here in the store, that answer isn't sent, and the pairing can be
/// looked at meanwhile.
#[test]
fn who_paired_is_stored_before_it_hears_so_and_without_the_core_held() {
    struct Slow {
        storing: Mutex<mpsc::Sender<()>>,
        stored: Mutex<mpsc::Receiver<()>>,
    }
    impl Senders for Slow {
        fn key(&self, _: &str) -> Option<[u8; 32]> {
            None
        }

        fn keep(&self, _: &Controller, name: Option<&str>) {
            assert_eq!(name, Some("Den"));
            lock(&self.storing).send(()).unwrap();
            lock(&self.stored).recv().unwrap();
        }

        fn forget(&self, _: &str) -> bool {
            false
        }
    }
    let (storing, stores) = mpsc::channel();
    let (store, stored) = mpsc::channel();
    let senders = Arc::new(Slow {
        storing: Mutex::new(storing),
        stored: Mutex::new(stored),
    });
    let core = unasked();
    let identity = crate::identity([5; 32]);
    let (receiver, incoming) =
        Receiver::start(identity, senders, Arc::clone(&core), localhost()).unwrap();
    let heard = heard(incoming);
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, receiver.port()));
    let pairing = pair(&[address], "Den").unwrap();
    let (pin, _) = pin_shown(&heard);
    let pairing = std::thread::spawn(move || pairing.finish(&pin));
    stores.recv().unwrap();
    let held = core.try_with(|core| core.pin().is_none());
    let (finished, told) = (pairing.is_finished(), heard.try_iter().count());
    store.send(()).unwrap();
    assert_eq!(held, Some(true), "held while it's stored");
    assert!(!finished, "heard before it's stored");
    assert!(told <= 1, "only the PIN that's done is told by then");
    pairing.join().unwrap().unwrap();
    assert_eq!(paired_next(&heard).as_deref(), Some("Den"));
}

#[test]
fn a_sender_forgotten_is_told_let_go_of_and_refused() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let (_sender, mut heard) = Sender::connect(&fake.addresses(), &paired, "Den", "1").unwrap();
    fake.wait_until(|played| played.connected == 1);
    assert!(fake.receiver().forget(&paired.id));
    assert_eq!(events::wait(&mut heard), Some(Event::Forgotten));
    assert_eq!(events::wait(&mut heard), None, "the last");
    assert!(matches!(
        Sender::connect(&fake.addresses(), &paired, "Den", "1"),
        Err(Error::Pairing(pairing::Error::Forgotten(_)))
    ));
    assert!(!fake.receiver().forget(&paired.id));
    assert!(fake.paired().is_empty());
}

#[test]
fn a_sender_asking_to_be_forgotten_is_and_its_casts_end() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let (_sender, mut heard) = Sender::connect(&fake.addresses(), &paired, "Den", "1").unwrap();
    fake.wait_until(|played| played.connected == 1);
    forget(&fake.addresses(), &paired).unwrap();
    // Forgotten before it says so, and the app told before it's told what
    // comes after, as a pairing.
    assert!(fake.paired().is_empty());
    assert_eq!(events::wait(&mut heard), Some(Event::Forgotten));
    let pairing = pair(&fake.addresses(), "Den").unwrap();
    let played = fake.wait_until(|played| played.pin.is_some());
    assert_eq!(played.forgotten, std::slice::from_ref(&paired.id));
    drop(played);
    drop(pairing);
    assert!(matches!(
        Sender::connect(&fake.addresses(), &paired, "Den", "1"),
        Err(Error::Pairing(pairing::Error::Forgotten(_)))
    ));

    // Asked again, it says it forgot it already, as it verifies.
    assert!(matches!(
        forget(&fake.addresses(), &paired),
        Err(Error::Pairing(pairing::Error::Forgotten(_)))
    ));
    assert_eq!(fake.played().forgotten.len(), 1);
}

#[test]
fn a_sender_that_cant_prove_who_it_is_isnt_forgotten() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let other = paired_with(&fake);
    for unproven in [
        // Its id, another's key.
        Paired {
            secret: other.secret,
            ..paired.clone()
        },
        // Another key, of no sender paired.
        Paired {
            secret: [9; 32],
            ..paired.clone()
        },
    ] {
        assert!(forget(&fake.addresses(), &unproven).is_err());
    }
    let kept: Vec<_> = fake.paired().into_iter().map(|c| c.id).collect();
    assert_eq!(kept, [paired.id.clone(), other.id.clone()]);
    assert!(fake.played().forgotten.is_empty());
    assert!(Sender::connect(&fake.addresses(), &paired, "Den", "1").is_ok());
}

#[test]
fn a_line_past_the_bound_ends_the_connection() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let mut raw = Raw::connect(fake.addresses()[0], &paired);
    raw.hello();
    fake.wait_until(|played| played.connected == 1);

    // The longest line is taken.
    let mut longest = br#"{"id":1,"do":"play"}"#.to_vec();
    longest.resize(MAX_LINE, b' ');
    longest.push(b'\n');
    raw.send(&longest).unwrap();
    assert_eq!(raw.said(), Some(Said::Done { re: 1 }));

    let _ = raw.send(&vec![b' '; MAX_LINE + 1]);
    assert!(raw.ends());
    fake.wait_until(|played| played.connected == 0);
}

#[test]
fn garbage_ends_the_connection_and_the_listener_goes_on() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let address = fake.addresses()[0];
    for garbage in [
        b"not json\n".as_slice(),
        b"{\"do\":\"play\"}\n",
        b"[1, 2]\n",
        b"{\"id\":-1,\"do\":\"play\"}\n",
    ] {
        let mut raw = Raw::connect(address, &paired);
        raw.hello();
        raw.send(garbage).unwrap();
        assert!(raw.ends(), "{garbage:?}");
    }
    // Saying something else first.
    let mut raw = Raw::connect(address, &paired);
    raw.send(b"{\"id\":0,\"do\":\"play\"}\n").unwrap();
    assert!(raw.ends());
    // Bytes that aren't sealed.
    let mut stream = TcpStream::connect(address).unwrap();
    let mut verify = Verify::new(&paired);
    write_frame(&mut stream, Kind::Verify, &verify.m1()).unwrap();
    let m3 = verify
        .m3(&expect(&mut stream, Kind::Verify).unwrap())
        .unwrap();
    write_frame(&mut stream, Kind::Verify, &m3).unwrap();
    expect(&mut stream, Kind::Verify).unwrap();
    stream.write_all(&[0x10, 0x00, 1, 2, 3]).unwrap();
    stream.write_all(&[0; 64]).unwrap();
    assert_eq!(stream.read(&mut [0; 16]).unwrap_or(0), 0);

    fake.wait_until(|played| played.connected == 0);
    let (mut sender, _heard) = Sender::connect(&[address], &paired, "Den", "1").unwrap();
    sender.status().unwrap();
    assert!(fake.played().commands.is_empty());
}

#[test]
fn what_isnt_known_or_checked_is_refused_and_the_connection_goes_on() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let mut raw = Raw::connect(fake.addresses()[0], &paired);
    raw.hello();
    raw.send(b"{\"id\":3,\"do\":\"dance\"}\n").unwrap();
    assert!(matches!(raw.said(), Some(Said::Refused { re: 3, .. })));
    raw.send(b"{\"id\":4,\"do\":\"load\",\"url\":\"file:///etc/passwd\"}\n")
        .unwrap();
    let Some(Said::Refused { re: 4, why }) = raw.said() else {
        panic!("taken");
    };
    assert!(why.contains("only network streams"), "{why}");
    raw.send(b"{\"id\":5,\"do\":\"seek\",\"time\":\"soon\"}\n")
        .unwrap();
    assert!(matches!(raw.said(), Some(Said::Refused { re: 5, .. })));
    raw.send(b"{\"id\":6,\"do\":\"status\"}\n").unwrap();
    assert!(matches!(raw.said(), Some(Said::Status { re: 6, .. })));
    let played = fake.played();
    assert_eq!(played.loaded, None);
    assert!(played.commands.is_empty(), "{:?}", played.commands);
}

#[test]
fn a_request_the_app_lets_go_of_is_refused() {
    let fake_identity = crate::identity([5; 32]);
    let (receiver, mut incoming) =
        Receiver::start(fake_identity, unpaired(), unasked(), localhost()).unwrap();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, receiver.port()));
    let app = std::thread::spawn(move || {
        let mut pin = None;
        while let Some(heard) = events::wait(&mut incoming) {
            match heard {
                Incoming::Pin { pin: shown, .. } => pin = Some(shown),
                Incoming::Connected(mut connection) => {
                    while let Some(asked) = events::wait(&mut connection.commands) {
                        drop(asked);
                    }
                }
                Incoming::PinDone | Incoming::Paired { .. } | Incoming::Forgot { .. } => {}
            }
            if let Some(pin) = pin.take() {
                return Some(pin);
            }
        }
        None
    });
    let pairing = pair(&[address], "Den").unwrap();
    let pin = app.join().unwrap().unwrap();
    let paired = pairing.finish(&pin).unwrap();
    // The app's thread took the PIN and went; one that lets go of each.
    let (mut sender, _) = Sender::connect(&[address], &paired, "Den", "1").unwrap();
    let Err(Error::Refused(why)) = sender.play() else {
        panic!("answered");
    };
    assert!(why.contains("isn't playing"), "{why}");
}

/// What a receiver hears, as it hears it, from a thread of its own.
pub(super) fn heard(mut incoming: Heard<Incoming>) -> mpsc::Receiver<Incoming> {
    let (heard, hearing) = mpsc::channel();
    std::thread::spawn(move || {
        while let Some(incoming) = events::wait(&mut incoming) {
            if heard.send(incoming).is_err() {
                return;
            }
        }
    });
    hearing
}

/// A receiver no sender paired with yet, where it is, and what it hears.
pub(super) fn receiving() -> (Receiver, SocketAddr, mpsc::Receiver<Incoming>) {
    receiving_within(ANSWER)
}

/// As `receiving`, the app given `limit` to answer each request.
fn receiving_within(limit: Duration) -> (Receiver, SocketAddr, mpsc::Receiver<Incoming>) {
    let identity = crate::identity([5; 32]);
    let clock = Clock::system();
    let (receiver, incoming) =
        Receiver::start_timed(identity, unpaired(), unasked(), localhost(), limit, clock).unwrap();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, receiver.port()));
    (receiver, address, heard(incoming))
}

/// The PIN shown next, and the name shown by it.
fn pin_shown(heard: &mpsc::Receiver<Incoming>) -> (String, Option<String>) {
    loop {
        if let Incoming::Pin { pin, from } = heard.recv().unwrap() {
            return (pin, from);
        }
    }
}

/// The name kept with the sender paired next.
pub(super) fn paired_next(heard: &mpsc::Receiver<Incoming>) -> Option<String> {
    loop {
        if let Incoming::Paired { name, .. } = heard.recv().unwrap() {
            return name;
        }
    }
}

/// Pair with the receiver at `address`, which `heard` hears, starting
/// with `m1` as pair-setup's M1, and the PIN it shows: the name it shows
/// by the PIN.
pub(super) fn pair_with_m1(
    address: SocketAddr,
    m1: &[u8],
    heard: &mpsc::Receiver<Incoming>,
) -> Option<String> {
    let mut stream = TcpStream::connect(address).unwrap();
    write_frame(&mut stream, Kind::Setup, m1).unwrap();
    let m2 = expect(&mut stream, Kind::Setup).unwrap();
    let (pin, from) = pin_shown(heard);
    let mut setup = Setup::new(&pin);
    write_frame(&mut stream, Kind::Setup, &setup.m3(&m2).unwrap()).unwrap();
    setup
        .m4(&expect(&mut stream, Kind::Setup).unwrap())
        .unwrap();
    write_frame(&mut stream, Kind::Setup, &setup.m5().unwrap()).unwrap();
    setup
        .m6(&expect(&mut stream, Kind::Setup).unwrap())
        .unwrap();
    from
}

/// Pair-setup's M1 saying the name `said`.
pub(super) fn m1_saying(said: impl AsRef<[u8]>) -> Vec<u8> {
    Tlv::decode(&Setup::new("").m1())
        .unwrap()
        .with(Tag::Name, said)
        .encode()
}

#[test]
fn a_sender_asking_to_pair_is_shown_and_kept_by_the_name_it_says() {
    let (_receiver, address, heard) = receiving();
    let pairing = pair(&[address], "Den").unwrap();
    let (pin, from) = pin_shown(&heard);
    assert_eq!(from.as_deref(), Some("Den"));
    pairing.finish(&pin).unwrap();
    assert_eq!(paired_next(&heard).as_deref(), Some("Den"));
}

#[test]
fn a_name_is_shown_without_what_could_mislead_and_none_shows_as_none() {
    let (_receiver, address, heard) = receiving();
    let long = "x".repeat(100);
    for (said, shown) in [
        (" \u{202e}Den\u{7} ", Some("Den")),
        (long.as_str(), Some(&long[..MAX_NAME])),
        ("", None),
        (" \u{2066}\n ", None),
    ] {
        let from = pair_with_m1(address, &m1_saying(said), &heard);
        assert_eq!(from.as_deref(), shown, "{said:?}");
        assert_eq!(paired_next(&heard).as_deref(), shown, "{said:?}");
    }
}

#[test]
fn a_sender_that_says_no_name_pairs_as_before() {
    let (_receiver, address, heard) = receiving();
    let from = pair_with_m1(address, &Setup::new("").m1(), &heard);
    assert_eq!(from, None);
    assert_eq!(paired_next(&heard), None);
}

/// A receiver that says it plays faster or slower than Plays plays is
/// heard at the nearest speed Plays plays at.
#[test]
fn a_speed_past_what_plays_plays_at_is_heard_as_the_nearest() {
    let told = [
        (10.0, 4.0),
        (0.01, 0.25),
        (0.0, 0.25),
        (-2.0, 0.25),
        (3.0, 3.0),
    ];
    let (_receiver, address, heard) = receiving();
    let paired = paired_at(address, &heard);
    let answers = Mutex::new(told.into_iter());
    app(heard, move |asked, _| {
        let (speed, _) = lock(&answers).next().unwrap();
        asked.status(Status {
            state: State::Playing,
            position: 1.0,
            duration: None,
            speed,
        });
    });
    let (mut sender, _) = Sender::connect(&[address], &paired, "Den", "1").unwrap();
    for (speed, heard) in told {
        assert_eq!(sender.status().unwrap().speed, heard, "{speed}");
    }
}
