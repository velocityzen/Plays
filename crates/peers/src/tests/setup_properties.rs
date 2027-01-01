use hegel::TestCase;
use hegel::generators as gs;
use pairing::Setup;

use super::*;

/// Whether `c` turns the text after it around.
fn turns(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A name as a sender might say it: any text, or any bytes.
pub(crate) fn said(tc: &TestCase) -> Vec<u8> {
    if tc.draw(gs::weighted_booleans(0.5)) {
        tc.draw(gs::binary().max_size(300))
    } else {
        tc.draw(gs::text().max_size(100)).into_bytes()
    }
}

#[hegel::test]
fn a_name_said_shows_nothing_that_could_mislead(tc: TestCase) {
    let said = said(&tc);
    let Some(name) = said_name(&Tlv::new().byte(Tag::State, 1).with(Tag::Name, &said)) else {
        return;
    };
    assert!(!name.is_empty());
    assert_eq!(name.trim(), name);
    assert!(name.chars().count() <= MAX_NAME, "{name:?}");
    assert!(
        name.chars().all(|c| !c.is_control() && !turns(c)),
        "{name:?}"
    );
}

#[hegel::test]
fn a_plain_name_is_shown_as_said(tc: TestCase) {
    let said =
        tc.draw(gs::from_regex(r"[A-Za-z0-9]([A-Za-z0-9 .'-]{0,62}[A-Za-z0-9])?").fullmatch(true));
    assert_eq!(said_name(&Tlv::new().with(Tag::Name, &said)), Some(said));
}

/// Whatever connections ask, leave and are refused, in whatever order: the
/// app shows a PIN exactly while the core has one, one connection pairs at a
/// time, no wrong PIN pairs anyone, and after too many no PIN is shown.
#[hegel::test]
fn the_pin_the_app_shows_is_the_one_the_core_has(tc: TestCase) {
    let identity = crate::identity([5; 32]);
    let mut core = Core::new();
    let mut now = Instant::now();
    let mut shown: Option<String> = None;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(40)) {
        let number = tc.draw(gs::integers::<u64>().max_value(2));
        let from = IpAddr::from([192, 0, 2, number as u8]);
        let before = core.holder();
        let happened = match tc.draw(gs::integers::<u8>().max_value(5)) {
            0 | 1 => {
                let m1 = Setup::new("").m1();
                core.setup(&identity, (number, from), &m1, now).unwrap().1
            }
            2 => {
                // A try at the PIN that is no proof of it.
                let m3 = Tlv::new()
                    .byte(Tag::State, 3)
                    .with(Tag::PublicKey, [7; 384])
                    .with(Tag::Proof, [7; 64])
                    .encode();
                core.setup(&identity, (number, from), &m3, now).unwrap().1
            }
            3 => core.release(number, now),
            4 => {
                let refused = core.refuse(now);
                assert!(refused.is_none_or(|refused| before == Some(refused)));
                None
            }
            _ => {
                now += Duration::from_secs(tc.draw(gs::integers::<u64>().max_value(7200)));
                None
            }
        };
        match happened {
            Some(Incoming::Pin { pin, .. }) => {
                assert!(before.is_none() && shown.is_none(), "two at once");
                assert!(core.wrong_pins() < MAX_WRONG_PINS, "one more to guess");
                assert_eq!(core.holder(), Some(number));
                shown = Some(pin);
            }
            Some(Incoming::PinDone) => assert!(shown.take().is_some(), "none shown"),
            None => {}
            happened => panic!("{happened:?}"),
        }
        assert_eq!(core.pin(), shown.as_deref());
        assert!(core.pin().is_none() || core.holder().is_some());
        assert!(core.wrong_pins() <= MAX_WRONG_PINS);
    }
}
