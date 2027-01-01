use x11rb::NONE;
use x11rb::protocol::randr::Rotation;

use super::*;
use crate::screens::refresh_rate::fitting::choose;
use crate::screens::xvfb::Server;

/// The refreshes per second of the modes that a test adds, with the size of the
/// monitor.
const RATES: [f64; 4] = [60.0, 50.0, 24.0, 23.976];

/// The screens of `server`, whose only monitor has modes with `RATES` and is
/// at 60 Hz; and that monitor's name and atom.
pub fn screens(server: &Server) -> (Screens, String, u32) {
    let mut screens = again(server);
    let x = screens.connected().unwrap();
    let ask = |connection: &RustConnection| {
        let monitors = connection.randr_get_monitors(x.root, true).unwrap();
        monitors.reply().unwrap().monitors.remove(0)
    };
    let monitor = ask(&x.connection);
    let output = monitor.outputs[0];
    for (width, rate) in RATES
        .map(|rate| (1600, rate))
        .into_iter()
        .chain([(800, 60.0)])
    {
        let name = format!("{width}@{rate}");
        let info = ModeInfo {
            width,
            height: 1000,
            htotal: 2000,
            vtotal: 1100,
            dot_clock: (rate * 2000.0 * 1100.0) as u32,
            name_len: name.len() as u16,
            ..ModeInfo::default()
        };
        let made = (x.connection)
            .randr_create_mode(x.root, info, name.as_bytes())
            .unwrap();
        let mode = made.reply().unwrap().mode;
        let added = x.connection.randr_add_output_mode(output, mode).unwrap();
        added.check().unwrap();
        if name == "1600@60" {
            let resources = (x.connection)
                .randr_get_screen_resources_current(x.root)
                .unwrap();
            let resources = resources.reply().unwrap();
            let set = x.connection.randr_set_crtc_config(
                resources.crtcs[0],
                x11rb::CURRENT_TIME,
                resources.config_timestamp,
                0,
                0,
                mode,
                Rotation::ROTATE0,
                &[output],
            );
            assert_eq!(set.unwrap().reply().unwrap().status, SetConfig::SUCCESS);
        }
    }
    let atom = ask(&x.connection).name;
    let name = screens.name(atom).unwrap();
    (screens, name, atom)
}

/// The screens of `server`, on another connection.
pub fn again(server: &Server) -> Screens {
    Screens {
        display: Some(server.display.clone()),
        ..Screens::default()
    }
}

/// The rate of `screen` now, on a connection of the test's own.
pub fn rate_of(server: &Server, screen: &str) -> f64 {
    again(server).modes(screen).unwrap().now.rate
}

fn near(rate: f64, wanted: f64) -> bool {
    (rate - wanted).abs() < 0.001
}

#[test]
fn a_monitor_has_the_modes_of_its_size_and_takes_each() {
    let Some(server) = Server::start() else {
        return;
    };
    let (mut screens, name, _) = screens(&server);
    let modes = screens.modes(&name).unwrap();
    assert!(near(modes.now.rate, 60.0), "{modes:?}");
    for rate in RATES {
        let listed = (modes.all.iter()).filter(|mode| near(mode.rate, rate));
        assert_eq!(listed.count(), 1, "{rate} once, not the smaller: {modes:?}");
        let mode = choose(&modes, modes.now, rate);
        screens.set(&name, mode).unwrap();
        assert!(near(rate_of(&server, &name), rate));
    }
}

/// Read before another change, a monitor still takes the next one.
#[test]
fn a_change_goes_on_after_someone_elses() {
    let Some(server) = Server::start() else {
        return;
    };
    let (mut screens, name, _) = screens(&server);
    let modes = screens.modes(&name).unwrap();
    let mut other = again(&server);
    let theirs = choose(&modes, modes.now, 50.0);
    other.set(&name, theirs).unwrap();
    assert_eq!(screens.modes(&name).unwrap().now, theirs);
    screens.set(&name, choose(&modes, modes.now, 24.0)).unwrap();
    assert!(near(rate_of(&server, &name), 24.0));
}

#[test]
fn a_monitor_that_is_not_there_has_no_modes_and_takes_none() {
    let Some(server) = Server::start() else {
        return;
    };
    let (mut screens, name, _) = screens(&server);
    let mode = screens.modes(&name).unwrap().now;
    assert_eq!(screens.modes("DP-9"), None);
    assert!(screens.set("DP-9", mode).is_err());
    assert_eq!(screens.name(NONE), None);
    let unknown = Mode {
        id: 0xffff_fff0,
        ..mode
    };
    assert!(screens.set(&name, unknown).is_err());
    assert!(near(rate_of(&server, &name), 60.0), "as it was");
}

#[test]
fn no_x_server_is_no_screens() {
    let mut screens = Screens {
        display: Some(":987".into()),
        ..Screens::default()
    };
    assert_eq!(screens.modes("DP-1"), None);
    assert_eq!(screens.name(1), None);
}

/// The X server ends and another starts on the same display, as after a
/// logout. The next change connects again. A server that another test starts
/// in between is on a display of its own.
#[test]
fn a_lost_connection_is_made_again() {
    let Some(mut server) = Server::start() else {
        return;
    };
    let (mut screens, name, _) = screens(&server);
    server.end();
    let other = Server::start().unwrap();
    assert_ne!(other.display, server.display);
    assert_eq!(screens.modes(&name), None);
    server.start_again();
    let (_, name, atom) = super::tests::screens(&server);
    assert_eq!(screens.name(atom), Some(name.clone()));
    assert!(screens.modes(&name).is_some());
}

#[test]
fn a_mode_that_does_not_show_whole_pictures_stands_for_itself_alone() {
    let whole = ModeInfo {
        id: 1,
        width: 1920,
        height: 1080,
        htotal: 2200,
        vtotal: 1125,
        dot_clock: 148_500_000,
        ..ModeInfo::default()
    };
    let interlaced = ModeInfo {
        id: 2,
        mode_flags: ModeFlag::INTERLACE,
        ..whole
    };
    let ids = |modes: Vec<ModeInfo>| modes.iter().map(|mode| mode.id).collect::<Vec<_>>();
    assert_eq!(ids(alike(whole, [whole, interlaced].into_iter())), [1]);
    assert_eq!(ids(alike(interlaced, [whole, interlaced].into_iter())), [2]);
    assert_eq!(rate(&whole), 60.0);
    assert_eq!(rate(&ModeInfo::default()), 0.0);
}
