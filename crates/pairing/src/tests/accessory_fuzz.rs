use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::controller::Setup;

const TAGS: [Tag; 9] = [
    Tag::Method,
    Tag::Identifier,
    Tag::Salt,
    Tag::PublicKey,
    Tag::Proof,
    Tag::EncryptedData,
    Tag::Error,
    Tag::Signature,
    Tag::Flags,
];

/// A message as anyone on the network might send or answer it: TLV8 at any
/// step, with the tags pairing reads and values of any length, often those
/// of its keys and proofs; or any bytes.
pub(crate) fn message(tc: &TestCase) -> Vec<u8> {
    if tc.draw(gs::weighted_booleans(0.1)) {
        return tc.draw(gs::binary().max_size(64));
    }
    let mut tlv = Tlv::new().byte(Tag::State, tc.draw(gs::integers::<u8>().max_value(7)));
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        let tag = TAGS[tc.draw(gs::integers::<usize>().max_value(TAGS.len() - 1))];
        let length = tc.draw(hegel::one_of!(
            gs::sampled_from(vec![0usize, 1, 16, 32, 64, 384]),
            gs::integers::<usize>().max_value(400),
        ));
        tlv = tlv.with(tag, tc.draw(gs::binary().min_size(length).max_size(length)));
    }
    tlv.encode()
}

/// Pair-setup with the PIN, to the end, or why not.
fn pair(accessory: &mut Accessory, pin: &str) -> Result<Outcome> {
    let mut setup = Setup::new(pin);
    let (m2, _) = accessory.setup(&setup.m1())?;
    let (m4, _) = accessory.setup(&setup.m3(&m2)?)?;
    setup.m4(&m4)?;
    let (m6, outcome) = accessory.setup(&setup.m5()?)?;
    setup.m6(&m6)?;
    Ok(outcome)
}

/// Whatever is sent to an accessory showing a PIN, by one who doesn't
/// know it, pairs no one and gives no secret; and the PIN still pairs
/// after it, unless a try at it spent it.
#[hegel::test]
fn messages_from_anyone_pair_no_one(tc: TestCase) {
    let mut accessory = Accessory::new(Identity::new("receiver"), Vec::new());
    accessory.offer_pin("2468");
    let mut connections = [Verifying::default(), Verifying::default()];
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(8)) {
        let message = message(&tc);
        let answered = if tc.draw(gs::booleans()) {
            accessory.setup(&message)
        } else {
            let connection = tc.draw(gs::integers::<usize>().max_value(1));
            accessory.verify(&mut connections[connection], &message)
        };
        if let Ok((_, outcome)) = answered {
            assert_eq!(outcome, Outcome::Going);
        }
    }
    assert!(accessory.paired().is_empty());
    if accessory.has_pin() {
        assert!(matches!(
            pair(&mut accessory, "2468"),
            Ok(Outcome::Paired(_))
        ));
    } else {
        assert_eq!(
            pair(&mut accessory, "2468").unwrap_err(),
            Error::pairing("it isn't taking pairings")
        );
    }
}

/// Messages from someone else between the steps of one who knows the PIN
/// never pair the someone else: the one paired, if any, is that one.
#[hegel::test]
fn messages_between_the_steps_pair_only_the_one_who_knows_the_pin(tc: TestCase) {
    let mut accessory = Accessory::new(Identity::new("receiver"), Vec::new());
    accessory.offer_pin("2468");
    let mut setup = Setup::new("2468");
    let between = |accessory: &mut Accessory| {
        if tc.draw(gs::weighted_booleans(0.3)) {
            let _ = accessory.setup(&message(&tc));
        }
    };
    let paired = (|| {
        between(&mut accessory);
        let (m2, _) = accessory.setup(&setup.m1())?;
        between(&mut accessory);
        let (m4, _) = accessory.setup(&setup.m3(&m2)?)?;
        between(&mut accessory);
        setup.m4(&m4)?;
        let (m6, _) = accessory.setup(&setup.m5()?)?;
        setup.m6(&m6)
    })();
    match paired {
        Ok(paired) => {
            assert_eq!(accessory.paired().len(), 1);
            assert_eq!(accessory.paired()[0].id, paired.id);
        }
        Err(_) => assert!(accessory.paired().is_empty()),
    }
}
