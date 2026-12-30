use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use network::events;
use pairing::{Accessory, Controller, Identity, Outcome, Verifying};

use super::*;
use crate::message::Opening;
use crate::receiver::request;
use crate::wire::read_frame;

/// A receiver by hand, which takes one sender, answers its hello, says
/// `lines` as they are, then goes.
pub(super) struct Speaking {
    pub address: SocketAddr,
    pub paired: Paired,
}

pub(super) fn speaking(lines: Vec<Vec<u8>>) -> Speaking {
    speaking_after(true, lines)
}

/// As `speaking`, which answers what the sender says first only where
/// `answers`.
pub(super) fn speaking_after(answers: bool, lines: Vec<Vec<u8>>) -> Speaking {
    let identity = crate::identity([4; 32]);
    let secret = [6; 32];
    let paired = Paired {
        id: "sender".into(),
        secret,
        accessory: identity.id().to_owned(),
        accessory_key: identity.public(),
    };
    let controller = Controller {
        id: "sender".into(),
        key: Identity::from_secret("sender", secret).public(),
    };
    let accessory = Accessory::new(identity, vec![controller]);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut verifying = Verifying::default();
        let secret = loop {
            let Ok(Some((_, message))) = read_frame(&mut stream) else {
                return;
            };
            let Ok((reply, outcome)) = accessory.verify(&mut verifying, &message) else {
                return;
            };
            if write_frame(&mut stream, Kind::Verify, &reply).is_err() {
                return;
            }
            if let Outcome::Secret { secret, .. } = outcome {
                break secret;
            }
        };
        let keys = wire::keys(&secret).swapped();
        let mut heard = Lines::new(Sealed::new(stream.try_clone().unwrap(), keys));
        let mut writer = Sealed::new(stream, keys);
        let Ok(Some(hello)) = heard.next() else {
            return;
        };
        let (id, _) = request::<Opening>(&hello).unwrap();
        if answers {
            write_line(&mut writer, &Said::Done { re: id }).unwrap();
        }
        for line in lines {
            let _ = writer.write_all(&[line.as_slice(), b"\n"].concat());
        }
    });
    Speaking { address, paired }
}

fn lines(lines: &[&str]) -> Vec<Vec<u8>> {
    lines.iter().map(|line| line.as_bytes().to_vec()).collect()
}

fn heard_all(heard: &mut Receiver<Event>) -> Vec<Event> {
    let mut all = Vec::new();
    while let Some(event) = events::wait(heard) {
        all.push(event);
    }
    all
}

#[test]
fn what_a_newer_receiver_says_is_let_go_of() {
    let receiver = speaking(lines(&[
        r#"{"said":"dancing"}"#,
        r#"{"said":"done","re":99}"#,
        r#"{"said":"ended"}"#,
        r#"{"said":"ended","with":"applause"}"#,
        r#"{"said":"replaced"}"#,
        r#"{"said":"ended"}"#,
    ]));
    let (mut sender, mut heard) =
        Sender::connect(&[receiver.address], &receiver.paired, "Den", "1").unwrap();
    assert_eq!(
        heard_all(&mut heard),
        [Event::Ended, Event::Ended, Event::Replaced]
    );
    assert!(matches!(sender.status(), Err(Error::Ended)));
}

#[test]
fn a_receiver_that_doesnt_speak_plays_is_gone() {
    for garbage in ["not json", r#"{"said":"ended""#, "\u{0}\u{1}"] {
        let receiver = speaking(lines(&[garbage, r#"{"said":"ended"}"#]));
        let (mut sender, mut heard) =
            Sender::connect(&[receiver.address], &receiver.paired, "Den", "1").unwrap();
        assert_eq!(heard_all(&mut heard), [Event::Gone], "{garbage}");
        assert!(matches!(sender.play(), Err(Error::Ended)));
    }
}

#[test]
fn a_receiver_that_goes_ends_what_waits_for_it() {
    let receiver = speaking(Vec::new());
    let (mut sender, mut heard) =
        Sender::connect(&[receiver.address], &receiver.paired, "Den", "1").unwrap();
    assert_eq!(heard_all(&mut heard), [Event::Gone]);
    assert!(matches!(sender.status(), Err(Error::Ended)));
}

/// A session past its hello, whose thread waits till it's let on (or the
/// gate is let go of), then does `reads`; the gate, what the session
/// tells, and where the receiver writes.
fn held(
    reads: impl FnOnce(&Inner, Sealed<TcpStream>) -> Event + Send + 'static,
) -> (Sender, mpsc::Sender<()>, Receiver<Event>, Sealed<TcpStream>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (theirs, _) = listener.accept().unwrap();
    let keys = wire::keys(&[6; 32]);
    let reading = Sealed::new(stream.try_clone().unwrap(), keys);
    let (events, heard) = events::events();
    let writer = Sealed::new(stream.try_clone().unwrap(), keys);
    let inner = Arc::new(Inner {
        stream,
        state: Mutex::default(),
        events,
    });
    let (gate, open) = mpsc::channel();
    let (reader, over) = (Arc::clone(&inner), Arc::clone(&inner));
    let work = move || {
        let _ = open.recv();
        reads(&reader, reading)
    };
    let ended = move |ended| over.ended(ended);
    let started = threads::start("reads".into(), work, ended);
    let sender = Sender {
        inner,
        writer,
        reader: Some(started.unwrap()),
    };
    (sender, gate, heard, Sealed::new(theirs, keys.swapped()))
}

/// What `sender` says of a status asked for before `then` is done, and
/// how the cast ended, as told by the time it says so.
fn asked_before(
    sender: &mut Sender,
    heard: &mut Receiver<Event>,
    then: impl FnOnce(),
) -> (Result<Status>, Option<Event>) {
    let inner = Arc::clone(&sender.inner);
    thread::scope(|scope| {
        let asking = scope.spawn(|| (sender.status(), heard.try_recv().ok()));
        while lock(&inner.state).waiting.is_empty() && !asking.is_finished() {
            thread::yield_now();
        }
        then();
        asking.join().unwrap()
    })
}

/// By the time what waits for an answer hears that the cast is over, how
/// it ended is told.
#[test]
fn how_it_ended_is_told_by_the_time_that_it_did_is() {
    let (mut sender, gate, mut heard, mut theirs) = held(read);
    write_line(&mut theirs, &Said::Forgot).unwrap();
    let (status, told) = asked_before(&mut sender, &mut heard, || gate.send(()).unwrap());
    assert!(matches!(status, Err(Error::Ended)), "{status:?}");
    assert_eq!(told, Some(Event::Forgotten));
}

/// Asked something as the receiver closed the connection, with what it said
/// last yet to be read: that's how it ended, not that it can't be written
/// to.
#[test]
fn what_cant_be_asked_any_more_waits_for_how_it_ended() {
    let (mut sender, gate, mut heard, mut theirs) = held(read);
    write_line(&mut theirs, &Said::Forgot).unwrap();
    // As once the receiver closed it.
    sender.inner.stream.shutdown(Shutdown::Write).unwrap();
    let (status, told) = asked_before(&mut sender, &mut heard, || gate.send(()).unwrap());
    assert!(matches!(status, Err(Error::Ended)), "{status:?}");
    assert_eq!(told, Some(Event::Forgotten));
}

/// Asked something once its thread read the last it will, but didn't say
/// so yet, a request hears that it's over as the thread does, however that
/// ends: it isn't left to wait till its time is up. One asked after hears
/// so at once.
#[test]
fn what_is_asked_as_the_cast_ends_hears_that_it_did() {
    for panics in [false, true] {
        let (mut sender, gate, mut heard, _theirs) = held(move |_, reading| {
            drop(reading);
            assert!(!panics, "a test has it panic");
            Event::Replaced
        });
        let (status, told) = asked_before(&mut sender, &mut heard, || gate.send(()).unwrap());
        assert!(matches!(status, Err(Error::Ended)), "{status:?}");
        let how = if panics { Event::Gone } else { Event::Replaced };
        assert_eq!(told, Some(how));
        let after = sender.status();
        assert!(matches!(after, Err(Error::Ended)), "{after:?}");
        assert!(lock(&sender.inner.state).waiting.is_empty());
        assert!(heard.try_recv().is_err(), "told once");
    }
}

/// Ended by our hand, the end is no news, and what waits hears of it all
/// the same.
#[test]
fn a_cast_we_end_tells_nothing_of_it() {
    let (mut sender, gate, mut heard, _theirs) = held(read);
    lock(&sender.inner.state).end();
    let inner = Arc::clone(&sender.inner);
    let (status, told) = asked_before(&mut sender, &mut heard, || {
        inner.stream.shutdown(Shutdown::Both).unwrap();
        gate.send(()).unwrap();
    });
    assert!(matches!(status, Err(Error::Ended)), "{status:?}");
    assert_eq!(told, None);
}

#[test]
fn a_receiver_that_isnt_the_one_paired_with_is_refused() {
    let receiver = speaking(Vec::new());
    let mut someone_else = receiver.paired.clone();
    someone_else.accessory_key = crate::identity([1; 32]).public();
    assert!(matches!(
        Sender::connect(&[receiver.address], &someone_else, "Den", "1"),
        Err(Error::Pairing(pairing::Error::Unproven(_)))
    ));
    let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = nobody.local_addr().unwrap();
    drop(nobody);
    assert!(matches!(
        Sender::connect(&[address], &receiver.paired, "Den", "1"),
        Err(Error::Io(_))
    ));
    assert!(matches!(pair(&[address], "Den"), Err(Error::Io(_))));
}

#[test]
fn only_json_is_heard() {
    assert_eq!(heard(br#"{"said":"stopped"}"#), Ok(Some(Said::Stopped)));
    assert_eq!(heard(br#"{"said":"dancing"}"#), Ok(None));
    assert_eq!(heard(b"[]"), Ok(None));
    assert!(heard(b"stopped").is_err());
    assert!(heard(b"").is_err());
}

#[test]
fn a_forget_is_done_once_the_receiver_answers_it_so() {
    let receiver = speaking_after(
        false,
        lines(&[
            r#"{"said":"ended"}"#,
            r#"{"said":"dancing"}"#,
            r#"{"said":"done","re":7}"#,
            r#"{"said":"done","re":1}"#,
        ]),
    );
    forget(&[receiver.address], &receiver.paired).unwrap();
}

#[test]
fn a_forget_refused_unanswered_or_to_another_receiver_fails() {
    let refused = speaking_after(false, lines(&[r#"{"said":"refused","re":1,"why":"no"}"#]));
    assert!(matches!(
        forget(&[refused.address], &refused.paired),
        Err(Error::Refused(why)) if why == "no"
    ));
    let gone = speaking_after(false, Vec::new());
    assert!(matches!(
        forget(&[gone.address], &gone.paired),
        Err(Error::Ended)
    ));
    // An answer to another request isn't to this one.
    let others = speaking_after(false, lines(&[r#"{"said":"done","re":7}"#]));
    assert!(matches!(
        forget(&[others.address], &others.paired),
        Err(Error::Ended)
    ));
    let garbage = speaking_after(false, lines(&["done"]));
    assert!(matches!(
        forget(&[garbage.address], &garbage.paired),
        Err(Error::Protocol(_))
    ));
    let receiver = speaking_after(false, Vec::new());
    let mut someone_else = receiver.paired.clone();
    someone_else.accessory_key = crate::identity([1; 32]).public();
    assert!(matches!(
        forget(&[receiver.address], &someone_else),
        Err(Error::Pairing(pairing::Error::Unproven(_)))
    ));
}
