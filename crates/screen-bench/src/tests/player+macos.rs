use super::*;

/// A session's dictionary, its screen said locked by `value`, if by any.
fn session(key: &str, value: Option<&CFType>) -> CFRetained<CFDictionary<CFString, CFType>> {
    let key = CFString::from_str(key);
    match value {
        Some(value) => CFDictionary::from_slices(&[&*key], &[value]),
        None => CFDictionary::from_slices(&[], &[]),
    }
}

const LOCKED: &str = "CGSSessionScreenIsLocked";

#[test]
fn a_locked_screen_is_said_so_before_any_run() {
    let yes: &CFType = CFBoolean::new(true);
    let one = CFNumber::new_i32(1);
    for value in [yes, &one] {
        let session = session(LOCKED, Some(value));
        assert!(locked(&session));
        assert_eq!(
            unlocked_in(Some(&session)),
            Err("the screen is locked: unlock it and run again".to_owned())
        );
    }
}

#[test]
fn a_screen_not_said_locked_runs() {
    let no: &CFType = CFBoolean::new(false);
    let zero = CFNumber::new_i32(0);
    let word = CFString::from_str("yes");
    let yes: &CFType = CFBoolean::new(true);
    for session in [
        session(LOCKED, Some(no)),
        session(LOCKED, Some(&zero)),
        session(LOCKED, Some(&word)),
        session(LOCKED, None),
        session("kCGSSessionOnConsoleKey", Some(yes)),
    ] {
        assert!(!locked(&session));
        assert_eq!(unlocked_in(Some(&session)), Ok(()));
    }
    assert_eq!(unlocked_in(None), Ok(()), "no session to say");
}
