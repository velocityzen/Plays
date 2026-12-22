use super::*;

#[test]
fn each_is_of_its_own_key_and_one_kept_is_the_same_again() {
    let first = Certificate::new().unwrap();
    let second = Certificate::new().unwrap();
    assert_ne!(first.fingerprint(), second.fingerprint());
    let kept = Certificate::of(first.der().to_vec(), first.key().to_vec()).unwrap();
    assert_eq!(kept, first);
    assert_eq!(kept.fingerprint(), first.fingerprint());
}

#[test]
fn one_with_another_s_key_or_none_is_refused() {
    let first = Certificate::new().unwrap();
    let second = Certificate::new().unwrap();
    let der = || first.der().to_vec();
    assert!(Certificate::of(der(), second.key().to_vec()).is_err());
    assert!(Certificate::of(der(), first.key()[..10].to_vec()).is_err());
    assert!(Certificate::of(Vec::new(), first.key().to_vec()).is_err());
}

/// What's logged of one doesn't give its key away.
#[test]
fn its_key_isnt_shown() {
    let certificate = Certificate::new().unwrap();
    let shown = format!("{certificate:?}");
    assert_eq!(shown, format!("Certificate({})", certificate.fingerprint()));
}
