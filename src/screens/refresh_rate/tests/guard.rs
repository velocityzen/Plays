//! The process that changes the screens back, against an X server.

use std::collections::BTreeMap;
use std::fs::File;

use super::super::fitting::{Mode, choose};
use super::super::matching::{Changed, System as _};
use super::super::x11::tests::{rate_of, screens};
use super::*;
use crate::screens::xvfb::Server;

/// The test that is the process, when a test starts it as one.
const PROCESS: &str = "screens::refresh_rate::guard::tests::this_is_the_process";

/// Not a check of its own: run by another test, it waits as Plays does.
#[test]
fn this_is_the_process() {
    ran();
}

fn guard(server: &Server) -> Guard {
    let mut plays = Command::new("/proc/self/exe");
    plays
        .args(["--exact", PROCESS, "--nocapture"])
        .env("DISPLAY", &server.display)
        .env_remove("WAYLAND_DISPLAY");
    Guard {
        started: None,
        plays,
    }
}

/// Plays ends: its end of the pipe closes, and nothing else is said. Returns
/// once the process did its work.
fn end_plays(mut guard: Guard) {
    let Started { mut child, pipe } = guard.started.take().unwrap();
    drop(pipe);
    assert!(child.wait().unwrap().success());
}

fn at_24_hz(server: &Server) -> (AllChanged, String) {
    let (mut screens, name, _) = screens(server);
    let modes = screens.modes(&name).unwrap();
    let set = choose(&modes, modes.now, 24.0);
    screens.set(&name, set).unwrap();
    let changed = Changed {
        own: modes.now,
        set,
    };
    (BTreeMap::from([(name.clone(), changed)]), name)
}

#[test]
fn the_screen_goes_back_when_plays_ends() {
    let Some(server) = Server::start() else {
        return;
    };
    let mut guard = guard(&server);
    let (changed, name) = at_24_hz(&server);
    guard.keep(&changed);
    assert_eq!(rate_of(&server, &name).round(), 24.0, "Plays still runs");
    end_plays(guard);
    assert_eq!(rate_of(&server, &name).round(), 60.0);
}

/// Changed back by Plays itself, the process has nothing to do and ends.
#[test]
fn a_screen_that_went_back_already_is_left_alone() {
    let Some(server) = Server::start() else {
        return;
    };
    let mut guard = guard(&server);
    let (changed, name) = at_24_hz(&server);
    guard.keep(&changed);
    guard.keep(&AllChanged::new());
    assert!(guard.started.is_none());
    assert_eq!(rate_of(&server, &name).round(), 24.0);
}

#[test]
fn a_rate_picked_since_stays_when_plays_ends() {
    let Some(server) = Server::start() else {
        return;
    };
    let mut guard = guard(&server);
    let (changed, name) = at_24_hz(&server);
    guard.keep(&changed);
    let mut other = super::super::x11::tests::again(&server);
    let modes = other.modes(&name).unwrap();
    other.set(&name, choose(&modes, modes.now, 50.0)).unwrap();
    end_plays(guard);
    assert_eq!(rate_of(&server, &name).round(), 50.0);
}

/// The process was killed: the next change starts another, also while some
/// other process still has its end of the pipe.
#[test]
fn a_process_that_ended_is_started_again() {
    let Some(server) = Server::start() else {
        return;
    };
    let mut guard = guard(&server);
    let (changed, name) = at_24_hz(&server);
    guard.keep(&changed);
    let started = guard.started.as_mut().unwrap();
    let its_end = File::open(format!("/proc/{}/fd/0", started.child.id())).unwrap();
    started.child.kill().unwrap();
    started.child.wait().unwrap();
    guard.keep(&changed);
    drop(its_end);
    end_plays(guard);
    assert_eq!(rate_of(&server, &name).round(), 60.0);
}

#[test]
fn the_last_whole_line_counts() {
    let mode = |id: u64, rate: f64| Mode { id, rate };
    let changed = |name: &str| {
        let changed = Changed {
            own: mode(1, 60.0),
            set: mode(2, 23.976),
        };
        AllChanged::from([(name.to_owned(), changed)])
    };
    let line = |name: &str| serde_json::to_string(&changed(name)).unwrap();
    let said = |text: &str| last_of(text.as_bytes());
    let (first, second) = (line("DP-1"), line("DP-2"));
    assert_eq!(said(&format!("{first}\n{second}\n")), changed("DP-2"));
    assert_eq!(
        said(&format!("{first}\n{}", &second[..20])),
        changed("DP-1")
    );
    assert_eq!(said(&format!("{first}\n{{}}\n")), AllChanged::new());
    assert_eq!(said("nonsense\n"), AllChanged::new());
    assert_eq!(said(""), AllChanged::new());
}

#[test]
fn a_program_that_cannot_start_changes_nothing() {
    let mut guard = Guard {
        started: None,
        plays: Command::new("/nowhere/plays"),
    };
    let changed = Changed {
        own: Mode { id: 1, rate: 60.0 },
        set: Mode { id: 2, rate: 24.0 },
    };
    guard.keep(&AllChanged::from([("DP-1".to_owned(), changed)]));
    assert!(guard.started.is_none());
}
