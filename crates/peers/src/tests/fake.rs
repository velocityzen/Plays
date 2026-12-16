use super::*;

/// What the fake heard of a pairing is there once the pairing's done, as
/// tests read it straight after.
#[test]
fn a_sender_paired_with_it_is_among_those_it_heard_pair() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let heard: Vec<_> = (fake.played().paired.iter())
        .map(|sender| sender.id.clone())
        .collect();
    assert_eq!(heard, [paired.id]);
}
