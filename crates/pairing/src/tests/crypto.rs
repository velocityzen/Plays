use super::*;

#[test]
fn opens_what_it_sealed_and_nothing_tampered_with() {
    let key = [5; 32];
    let sealed = seal(&key, message_nonce("PS-Msg05"), b"aad", b"hello");
    assert_eq!(sealed.len(), 5 + 16);
    assert_eq!(
        open(&key, message_nonce("PS-Msg05"), b"aad", &sealed).unwrap(),
        b"hello"
    );
    assert!(open(&key, message_nonce("PS-Msg06"), b"aad", &sealed).is_err());
    assert!(open(&key, message_nonce("PS-Msg05"), b"other", &sealed).is_err());
    assert!(open(&[6; 32], message_nonce("PS-Msg05"), b"aad", &sealed).is_err());
}

#[test]
fn a_frames_nonce_is_its_number_little_endian() {
    assert_eq!(counter_nonce(1), [1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(nonce(counter_nonce(258))[4..6], [2, 1]);
}

#[test]
fn keys_from_one_secret_differ_by_salt_and_info() {
    let key = derive(b"secret", "Salt", "Info");
    assert_eq!(key, derive(b"secret", "Salt", "Info"));
    assert_ne!(key, derive(b"secret", "Salt", "Other"));
    assert_ne!(key, derive(b"secret", "Other", "Info"));
    assert_ne!(key, derive(b"other", "Salt", "Info"));
}
