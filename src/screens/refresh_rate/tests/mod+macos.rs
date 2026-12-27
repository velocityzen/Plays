//! The modes of the Mac's own screens. Nothing here changes a screen.

use objc2_core_graphics::CGMainDisplayID;

use super::*;

/// The mode in use is one of those that show the same picture, and each has an
/// id of its own.
#[test]
fn the_mode_in_use_is_one_of_the_screens_modes() {
    let main = CGMainDisplayID();
    let modes = Native.modes(&main.to_string()).expect("a screen");
    assert!(modes.all.contains(&modes.now), "{modes:?}");
    let mut ids: Vec<u64> = modes.all.iter().map(|mode| mode.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), modes.all.len(), "{modes:?}");
}

#[test]
fn a_screen_that_is_not_there_has_no_modes_and_takes_none() {
    let mode = Mode { id: 1, rate: 60.0 };
    for none in ["4294967295", "", "Projector"] {
        assert_eq!(Native.modes(none), None, "{none:?}");
        assert!(Native.set(none, mode).is_err(), "{none:?}");
    }
}

#[test]
fn a_mode_that_the_screen_does_not_have_is_an_error() {
    let main = CGMainDisplayID();
    let mode = Mode {
        id: u64::MAX,
        rate: 24.0,
    };
    let err = Native.set(&main.to_string(), mode).unwrap_err();
    assert_eq!(err, "no such mode");
}
