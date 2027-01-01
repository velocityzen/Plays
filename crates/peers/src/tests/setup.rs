use pairing::{Paired, Setup};

use super::*;

/// The address of connection `number`.
fn at(number: u64) -> (u64, IpAddr) {
    (number, IpAddr::from([192, 0, 2, number as u8]))
}

/// A core, and the identity of its receiver.
fn core() -> (Core, Identity) {
    (Core::new(), crate::identity([5; 32]))
}

/// The error code that `reply` says, if it's a refusal.
fn refused(reply: &[u8]) -> Option<u8> {
    Tlv::decode(reply)
        .unwrap()
        .get(Tag::Error)
        .map(|code| code[0])
}

/// Connection `number` asks to pair: the answer, and the PIN shown for it.
fn ask(core: &mut Core, identity: &Identity, number: u64, now: Instant) -> (Vec<u8>, String) {
    let m1 = Setup::new("").m1();
    let (m2, happened) = core.setup(identity, at(number), &m1, now).unwrap();
    let Some(Incoming::Pin { pin, from: None }) = happened else {
        panic!("no PIN shown: {happened:?}, {:?}", refused(&m2));
    };
    assert_eq!(core.pin(), Some(pin.as_str()));
    assert!(core.is_pairing(number));
    (m2, pin)
}

/// Why connection `number`, asking to pair, is shown no PIN.
fn turned_away(core: &mut Core, identity: &Identity, number: u64, now: Instant) -> Option<u8> {
    let m1 = Setup::new("").m1();
    let (reply, happened) = core.setup(identity, at(number), &m1, now).unwrap();
    assert!(happened.is_none(), "{happened:?}");
    assert!(!core.is_pairing(number));
    refused(&reply)
}

/// Connection `number` tries `pin`, answered `m2` as it asked: what comes of
/// it, and the pairing under way if that's the PIN.
fn try_pin(
    core: &mut Core,
    identity: &Identity,
    number: u64,
    (m2, pin): (&[u8], &str),
) -> (Option<Incoming>, pairing::Result<Setup>) {
    let mut setup = Setup::new(pin);
    let m3 = setup.m3(m2).unwrap();
    let (m4, happened) = core
        .setup(identity, at(number), &m3, Instant::now())
        .unwrap();
    let proven = setup.m4(&m4).map(|_| setup);
    (happened, proven)
}

/// Connection `number`, which proved the PIN, says who it is.
fn finish(core: &mut Core, identity: &Identity, number: u64, setup: Setup) -> Paired {
    let m5 = setup.m5().unwrap();
    let (m6, happened) = core
        .setup(identity, at(number), &m5, Instant::now())
        .unwrap();
    let paired = setup.m6(&m6).unwrap();
    let Some(Incoming::Paired { sender, name: None }) = happened else {
        panic!("not paired: {happened:?}");
    };
    assert_eq!(sender.id, paired.id);
    paired
}

/// Any PIN but `pin`.
fn other_than(pin: &str) -> &'static str {
    if pin == "0000" { "0001" } else { "0000" }
}

#[test]
fn the_right_pin_pairs_and_is_spent_as_it_is_tried() {
    let (mut core, identity) = core();
    let (m2, pin) = ask(&mut core, &identity, 1, Instant::now());
    let (happened, proven) = try_pin(&mut core, &identity, 1, (&m2, &pin));
    assert!(matches!(happened, Some(Incoming::PinDone)), "{happened:?}");
    assert_eq!(core.pin(), None);
    assert!(core.is_pairing(1), "it has yet to say who it is");
    assert_eq!(
        turned_away(&mut core, &identity, 2, Instant::now()),
        Some(BUSY)
    );

    finish(&mut core, &identity, 1, proven.unwrap());
    assert!(!core.is_pairing(1));
    assert!(core.release(1, Instant::now()).is_none(), "nothing shown");
    ask(&mut core, &identity, 2, Instant::now());
}

/// Each wrong PIN counts till one pairs, and after so many no PIN is shown to
/// anyone, however long they wait.
#[test]
fn wrong_pins_are_counted_up_to_the_limit_and_a_pairing_starts_them_over() {
    let (mut core, identity) = core();
    let now = Instant::now();
    let wrong = |core: &mut Core, times: u32| {
        assert_eq!(core.wrong_pins(), times - 1);
        let (m2, pin) = ask(core, &identity, 1, now);
        let (happened, proven) = try_pin(core, &identity, 1, (&m2, other_than(&pin)));
        assert!(matches!(happened, Some(Incoming::PinDone)), "{happened:?}");
        assert!(matches!(proven, Err(pairing::Error::WrongPin)));
        assert_eq!((core.wrong_pins(), core.pin()), (times, None));
        assert!(!core.is_pairing(1));
    };
    for times in 1..MAX_WRONG_PINS {
        wrong(&mut core, times);
    }
    let (m2, pin) = ask(&mut core, &identity, 1, now);
    let (_, proven) = try_pin(&mut core, &identity, 1, (&m2, &pin));
    finish(&mut core, &identity, 1, proven.unwrap());
    assert_eq!(core.wrong_pins(), 0);

    for times in 1..=MAX_WRONG_PINS {
        wrong(&mut core, times);
    }
    for number in [1, 2] {
        let later = now + MAX_WAIT * 2;
        assert_eq!(
            turned_away(&mut core, &identity, number, later),
            Some(MAX_TRIES)
        );
    }
}

/// A second sender neither takes the PIN of the first nor spends it, at any
/// step, nor ends its pairing by going.
#[test]
fn a_second_sender_leaves_the_pairing_of_the_first_as_it_is() {
    let (mut core, identity) = core();
    let now = Instant::now();
    let (m2, pin) = ask(&mut core, &identity, 1, now);
    assert_eq!(turned_away(&mut core, &identity, 2, now), Some(BUSY));
    let m3 = Setup::new(&pin).m3(&m2).unwrap();
    let (reply, happened) = core.setup(&identity, at(2), &m3, now).unwrap();
    assert_eq!(refused(&reply), Some(AUTHENTICATION));
    assert!(happened.is_none(), "{happened:?}");
    assert!(core.release(2, now).is_none());
    assert_eq!((core.pin(), core.wrong_pins()), (Some(pin.as_str()), 0));

    let (_, proven) = try_pin(&mut core, &identity, 1, (&m2, &pin));
    finish(&mut core, &identity, 1, proven.unwrap());
}

/// Refused by the user, not even the right PIN pairs, its connection is to be
/// closed, and the PIN is shown till it is. No one is shown another for a
/// while.
#[test]
fn a_pairing_the_user_refuses_ends_even_with_the_right_pin() {
    let (mut core, identity) = core();
    let now = Instant::now();
    assert_eq!(core.refuse(now), None, "none to refuse");
    let (m2, pin) = ask(&mut core, &identity, 7, now);
    assert_eq!(core.refuse(now), Some(7));
    assert_eq!(core.refuse(now), None, "refused already");
    let m3 = Setup::new(&pin).m3(&m2).unwrap();
    let (reply, happened) = core.setup(&identity, at(7), &m3, now).unwrap();
    assert_eq!(refused(&reply), Some(AUTHENTICATION));
    assert!(happened.is_none(), "{happened:?}");

    assert!(matches!(core.release(7, now), Some(Incoming::PinDone)));
    assert!(core.release(7, now).is_none(), "told once");
    assert_eq!((core.pin(), core.wrong_pins()), (None, 0));
    let just_before = now + AFTER_CANCEL - Duration::from_secs(1);
    assert_eq!(
        turned_away(&mut core, &identity, 8, just_before),
        Some(BACKOFF)
    );
    ask(&mut core, &identity, 8, now + AFTER_CANCEL);
}

/// A connection lost with its PIN shown takes that with it, and one lost
/// after it proved the PIN leaves the next to pair. Neither counts as wrong.
#[test]
fn a_connection_lost_ends_its_pairing_at_any_step() {
    let (mut core, identity) = core();
    let now = Instant::now();
    ask(&mut core, &identity, 1, now);
    assert!(matches!(core.release(1, now), Some(Incoming::PinDone)));
    assert_eq!((core.pin(), core.is_pairing(1)), (None, false));

    let (m2, pin) = ask(&mut core, &identity, 2, now);
    let (_, proven) = try_pin(&mut core, &identity, 2, (&m2, &pin));
    proven.unwrap();
    assert!(core.release(2, now).is_none(), "its PIN is done already");
    assert!(!core.is_pairing(2));
    assert_eq!(core.wrong_pins(), 0);
    ask(&mut core, &identity, 3, now);
}

/// A message that can't be read changes nothing.
#[test]
fn a_message_that_cant_be_read_leaves_the_pairing_as_it_is() {
    let (mut core, identity) = core();
    let now = Instant::now();
    let (_, pin) = ask(&mut core, &identity, 1, now);
    for message in [&[1, 200, 3][..], &[]] {
        assert!(core.setup(&identity, at(1), message, now).is_err());
        assert_eq!(core.pin(), Some(pin.as_str()));
        assert!(core.is_pairing(1));
    }
}

/// Another address doesn't wait for what one left, but does after a cancel;
/// no wait is longer than `MAX_WAIT`, after which what came before counts
/// no more.
#[test]
fn an_address_waits_for_what_it_left_and_all_for_what_was_cancelled() {
    let [one, other] = [1, 2].map(|n| IpAddr::from([192, 0, 2, n]));
    let mut waits = Waits::default();
    let mut now = Instant::now();
    for _ in 0..40 {
        waits.left(one, now);
    }
    assert!(waits.hold(one, now + MAX_WAIT - Duration::from_secs(1)));
    assert!(!waits.hold(one, now + MAX_WAIT));
    assert!(!waits.hold(other, now));

    for _ in 0..40 {
        waits.cancelled(other, now);
    }
    assert!(waits.hold(one, now + MAX_WAIT - Duration::from_secs(1)));
    now += MAX_WAIT * 2;
    assert!(!waits.hold(one, now) && !waits.hold(other, now));
    waits.cancelled(other, now);
    assert_eq!(waits.everyone, Some(now + AFTER_CANCEL));
    assert_eq!(waits.left.len(), 1, "what's over is let go of");
}
