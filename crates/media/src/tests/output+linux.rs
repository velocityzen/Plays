use super::*;

#[test]
fn what_alsa_says_while_listing_is_caught_not_printed() {
    let (opened, said) = os::alsa_said(|| {
        alsa::PCM::new("plays-no-such-output", alsa::Direction::Playback, true).is_ok()
    });
    assert!(!opened);
    assert!(said.contains("plays-no-such-output"), "{said:?}");
}
