use super::*;
use compositor::{Compositor, Next, Screen};

#[path = "compositor.rs"]
mod compositor;

/// A 4K screen, one that is off, and a small one at 144 Hz.
fn desktop() -> Compositor {
    let screen = |name, modes: &[_], now| Screen {
        name,
        modes: modes.to_vec(),
        now,
    };
    let tv = [
        (3840, 2160, 60_000),
        (3840, 2160, 23_976),
        (1920, 1080, 24_000),
        (3840, 2160, 50_000),
    ];
    let small = [(1920, 1080, 144_000), (1920, 1080, 48_000)];
    Compositor::start(vec![
        screen("HDMI-A-1", &tv, Some(0)),
        screen("DP-1", &small, None),
        screen("eDP-1", &small, Some(0)),
    ])
}

fn screens(on: &Compositor) -> Screens {
    Screens {
        socket: Some(on.socket.clone()),
        ..Screens::default()
    }
}

fn mode(refresh: u32) -> Mode {
    Mode {
        id: refresh.into(),
        rate: f64::from(refresh) / 1000.0,
    }
}

#[test]
fn a_screen_has_the_modes_of_its_size_and_takes_each() {
    let desktop = desktop();
    let mut screens = screens(&desktop);
    assert!(screens.are_there());
    let modes = screens.modes("HDMI-A-1").unwrap();
    assert_eq!(modes.now, mode(60_000));
    assert_eq!(modes.all, [60_000, 23_976, 50_000].map(mode));
    for (refresh, shows) in [(23_976, 23_976), (50_000, 50_000), (60_000, 60_000)] {
        screens.set("HDMI-A-1", mode(refresh)).unwrap();
        assert_eq!(desktop.shows("HDMI-A-1"), Some((3840, 2160, shows)));
        assert_eq!(screens.modes("HDMI-A-1").unwrap().now, mode(refresh));
        assert_eq!(desktop.shows("eDP-1"), Some((1920, 1080, 144_000)));
        assert_eq!(desktop.shows("DP-1"), None, "it stays off");
    }
}

/// As gpui names a screen (`PlatformDisplay::name` on Wayland).
#[test]
fn a_head_is_found_by_the_name_that_gpui_gives_its_screen() {
    let desktop = desktop();
    let mut screens = screens(&desktop);
    let name = screens.name("A test's screen (eDP-1)");
    assert_eq!(name.as_deref(), Some("eDP-1"));
    assert_eq!(screens.name("A test's screen (DP-9)"), None);

    let sway = "Dell Inc. DELL U2720Q ABC123 (DP-1)";
    assert_eq!(shown_name("DP-1", sway), sway);
    assert_eq!(shown_name("eDP-1", "Built-in"), "Built-in (eDP-1)");
    assert_eq!(shown_name("HEADLESS-1", ""), "HEADLESS-1");
}

#[test]
fn a_change_refused_or_of_nothing_there_is_an_error() {
    let desktop = desktop();
    let mut screens = screens(&desktop);
    desktop.desktop.lock().unwrap().next = Next::Refuses;
    assert!(screens.set("HDMI-A-1", mode(23_976)).is_err());
    desktop.desktop.lock().unwrap().next = Next::Applies;
    assert!(screens.set("DP-9", mode(60_000)).is_err(), "no such screen");
    assert!(
        screens.set("HDMI-A-1", mode(24_000)).is_err(),
        "a smaller one"
    );
    assert!(
        screens.set("DP-1", mode(48_000)).is_err(),
        "one that is off"
    );
    assert_eq!(screens.modes("DP-1"), None);
    assert_eq!(desktop.shows("HDMI-A-1"), Some((3840, 2160, 60_000)));
    screens.set("HDMI-A-1", mode(23_976)).unwrap();
}

/// Something else changes the screens at the same moment: the change is made
/// again, but not forever.
#[test]
fn a_change_that_came_late_is_made_again() {
    let desktop = desktop();
    let mut screens = screens(&desktop);
    desktop.desktop.lock().unwrap().next = Next::IsLate(2);
    screens.set("HDMI-A-1", mode(23_976)).unwrap();
    assert_eq!(desktop.shows("HDMI-A-1"), Some((3840, 2160, 23_976)));
    desktop.desktop.lock().unwrap().next = Next::IsLate(9);
    assert!(screens.set("HDMI-A-1", mode(60_000)).is_err());
    assert_eq!(desktop.shows("HDMI-A-1"), Some((3840, 2160, 23_976)));
}

/// The compositor ends, as at a logout.
#[test]
fn a_compositor_that_went_away_has_no_screens() {
    let desktop = desktop();
    let mut screens = screens(&desktop);
    assert!(screens.are_there());
    drop(desktop);
    assert!(!screens.are_there());
    assert_eq!(screens.modes("HDMI-A-1"), None);
    assert!(screens.set("HDMI-A-1", mode(60_000)).is_err());
}
