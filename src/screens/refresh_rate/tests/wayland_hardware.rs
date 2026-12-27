//! Refresh rates on the compositor that `WAYLAND_DISPLAY` names.

use test_skipped::{Need, skip};

use super::*;

/// The screens of the compositor, where it lets apps change them; or else
/// none, and why.
fn live() -> Option<(Screens, Vec<String>)> {
    if Connection::connect_to_env().is_err() {
        let why = "no Wayland compositor (WAYLAND_DISPLAY) to change screens on";
        skip(Need::Wayland, why);
        return None;
    }
    let mut screens = Screens::default();
    if !screens.are_there() {
        skip(Need::Wayland, "the compositor keeps its refresh rate");
        return None;
    }
    let heads = &screens.asked().unwrap().state.heads;
    let names = heads.iter().map(|head| head.name.clone()).collect();
    Some((screens, names))
}

/// Each head takes each of its rates, and the others stay as they are.
#[test]
fn each_screen_takes_its_rates_and_goes_back() {
    let Some((mut screens, names)) = live() else {
        return;
    };
    for name in &names {
        let modes = screens.modes(name).expect("a mode in use");
        for &mode in &modes.all {
            screens.set(name, mode).unwrap();
            assert_eq!(Screens::default().modes(name).unwrap().now, mode);
        }
        screens.set(name, modes.now).unwrap();
        assert_eq!(screens.modes(name), Some(modes));
    }
}

#[test]
fn a_screen_or_a_rate_that_is_not_there_is_an_error() {
    let Some((mut screens, names)) = live() else {
        return;
    };
    let now = screens.modes(&names[0]).expect("a mode in use").now;
    assert_eq!(screens.modes("DP-99"), None);
    assert_eq!(screens.name("DP-99"), None);
    assert!(screens.set("DP-99", now).is_err());
    let unknown = Mode { id: 1, ..now };
    assert!(screens.set(&names[0], unknown).is_err());
    assert_eq!(screens.modes(&names[0]).unwrap().now, now);
}
