use super::*;
use crate::message::Said;
use crate::receiver::tests::Raw;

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

/// What it does as it's told and its answer are one step: what a test has
/// it tell once it does so comes after the answer.
#[test]
fn what_it_tells_once_it_does_as_told_comes_after_its_answer() {
    let fake = Fake::start();
    let paired = paired_with(&fake);
    let mut raw = Raw::connect(fake.addresses()[0], &paired);
    raw.hello();
    for id in 1..=20 {
        raw.send(format!("{{\"id\":{id},\"do\":\"play\"}}\n").as_bytes())
            .unwrap();
        drop(fake.wait_until(|played| played.commands.len() == id));
        fake.tell(&Event::Ended);
        assert_eq!(raw.said(), Some(Said::Done { re: id as u64 }));
        assert_eq!(raw.said(), Some(Said::Ended));
    }
}
