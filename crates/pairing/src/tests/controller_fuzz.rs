use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::accessory::{Accessory, Controller, Identity, Outcome, Verifying};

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

/// A message as anyone on the network might answer: TLV8 at any step,
/// with the tags pairing reads and values of any length, often those of
/// its keys and proofs; or any bytes.
fn message(tc: &TestCase) -> Vec<u8> {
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

/// An accessory that takes `pin` however often it's tried.
fn accessory(id: &str, pin: &str) -> Accessory {
    let mut accessory = Accessory::new(Identity::new(id), Vec::new());
    accessory.keep_pin(pin);
    accessory
}

/// Whatever an accessory answers that takes another PIN, or anyone else,
/// at each step, a controller with the PIN pairs with no one.
#[hegel::test]
fn answers_from_any_but_one_taking_the_pin_pair_with_no_one(tc: TestCase) {
    let pin = |tc: &TestCase| tc.draw(gs::from_regex(r"[0-9]{4}").fullmatch(true));
    let (typed, taken) = (pin(&tc), pin(&tc));
    tc.assume(typed != taken);
    let mut impostor = accessory("receiver", &taken);
    let mut answer = |asked: &[u8]| {
        let answered = impostor.setup(asked).map(|(answer, _)| answer);
        match answered {
            Ok(answer) if tc.draw(gs::booleans()) => answer,
            _ => message(&tc),
        }
    };
    let mut setup = Setup::new(&typed);
    let paired = (|| {
        let m2 = answer(&setup.m1());
        let m4 = answer(&setup.m3(&m2)?);
        setup.m4(&m4)?;
        let m6 = answer(&setup.m5()?);
        setup.m6(&m6)
    })();
    assert!(paired.is_err(), "paired with {paired:?}");
}

/// Whatever answers pair-verify's M1, it isn't taken to say the pairing
/// is forgotten: only the accessory paired with can, once proven.
#[hegel::test]
fn no_answer_to_m1_says_the_pairing_is_forgotten(tc: TestCase) {
    let mut ours = accessory("receiver", "2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = ours.setup(&setup.m1()).unwrap();
    let (m4, _) = ours.setup(&setup.m3(&m2).unwrap()).unwrap();
    setup.m4(&m4).unwrap();
    let (m6, _) = ours.setup(&setup.m5().unwrap()).unwrap();
    let paired = setup.m6(&m6).unwrap();
    let mut verify = Verify::new(&paired);
    let m2 = if tc.draw(gs::booleans()) {
        message(&tc)
    } else {
        let other = accessory("receiver", "2468");
        other
            .verify(&mut Verifying::default(), &verify.m1())
            .map(|(m2, _)| m2)
            .unwrap()
    };
    let answered = verify.m3(&m2);
    assert!(
        !matches!(answered, Err(Error::Forgotten(_))),
        "{answered:?}"
    );
}

/// Who answers pair-verify.
#[derive(Debug, Clone, Copy)]
enum Who {
    Anyone,
    /// An accessory by the same id that knows this controller, with a key
    /// of its own: as the one paired with is, once reset and paired again.
    Reset,
    TheOnePairedWith,
}

/// Pair-verify gives a secret only with the accessory paired with, and the
/// same secret it gives: answers from anyone, or from an accessory reset
/// and paired again, give none.
#[hegel::test]
fn verifying_gives_the_secret_only_of_the_accessory_paired_with(tc: TestCase) {
    let mut ours = accessory("receiver", "2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = ours.setup(&setup.m1()).unwrap();
    let (m4, _) = ours.setup(&setup.m3(&m2).unwrap()).unwrap();
    setup.m4(&m4).unwrap();
    let (m6, _) = ours.setup(&setup.m5().unwrap()).unwrap();
    let paired = setup.m6(&m6).unwrap();
    let known = Controller {
        id: paired.id.clone(),
        key: SigningKey::from_bytes(&paired.secret)
            .verifying_key()
            .to_bytes(),
    };
    let reset = Accessory::new(Identity::new("receiver"), vec![known]);

    let who = tc.draw(gs::sampled_from(vec![
        Who::Anyone,
        Who::Reset,
        Who::TheOnePairedWith,
    ]));
    let mut verifying = Verifying::default();
    let mut answer = |asked: &[u8]| -> (Vec<u8>, Option<Outcome>) {
        let accessory = match who {
            Who::Anyone => return (message(&tc), None),
            Who::Reset => &reset,
            Who::TheOnePairedWith => &ours,
        };
        match accessory.verify(&mut verifying, asked) {
            Ok((answer, outcome)) => (answer, Some(outcome)),
            Err(_) => (message(&tc), None),
        }
    };
    let mut verify = Verify::new(&paired);
    let (m2, _) = answer(&verify.m1());
    let secret = verify.m3(&m2).and_then(|m3| {
        let (m4, outcome) = answer(&m3);
        verify.m4(&m4).map(|secret| (secret, outcome))
    });
    match (who, secret) {
        (Who::TheOnePairedWith, Ok((secret, outcome))) => assert_eq!(
            outcome,
            Some(Outcome::Secret {
                secret: secret.to_vec(),
                controller: Some(paired.id.clone()),
            })
        ),
        (Who::TheOnePairedWith, Err(err)) => panic!("not verified: {err}"),
        (who, secret) => assert!(secret.is_err(), "{who:?} gave a secret"),
    }
}
