use std::io::{Read, Write};

use super::*;

/// The receiver writes events with the key the sender reads them with,
/// and the control connection's keys aren't the events'.
#[test]
fn events_are_read_with_what_the_receiver_writes_them_with() {
    let secret = b"a secret both sides have";
    let mut receiver = Sealed::new(Vec::new(), events(secret).swapped());
    receiver.write_all(b"an event").unwrap();
    let frame = receiver.get_ref().clone();

    let mut sender = Sealed::new(frame.as_slice(), events(secret));
    let mut read = [0; 8];
    sender.read_exact(&mut read).unwrap();
    assert_eq!(&read, b"an event");

    let mut wrong = Sealed::new(frame.as_slice(), control(secret));
    assert!(wrong.read_exact(&mut read).is_err());
}

/// The keys are as the receiver names them: it writes events with
/// `Events-Write-Encryption-Key`, which the sender reads with.
#[test]
fn events_keys_are_named_from_the_receivers_side() {
    let secret = b"a secret both sides have";
    let keys = events(secret);
    let named = |info| pairing::crypto::derive(secret, "Events-Salt", info);
    assert_eq!(keys.read, named("Events-Write-Encryption-Key"));
    assert_eq!(keys.write, named("Events-Read-Encryption-Key"));
}
