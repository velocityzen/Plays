//! Plays: a window kept above other apps' windows, still in Mission
//! Control and ⌘`'s round, and able to go full screen.

use super::*;
use cocoa::appkit::NSWindowCollectionBehavior as B;

const DEFAULT: B = B::NSWindowCollectionBehaviorDefault;
const MANAGED: B = B::NSWindowCollectionBehaviorManaged;
const IN_ROUND: B = B::NSWindowCollectionBehaviorParticipatesInCycle;
const FULL_SCREEN: B = B::NSWindowCollectionBehaviorFullScreenPrimary;
const TRANSIENT: B = B::NSWindowCollectionBehaviorTransient;
const STATIONARY: B = B::NSWindowCollectionBehaviorStationary;
const ALL_SPACES: B = B::NSWindowCollectionBehaviorCanJoinAllSpaces;

/// A window kept on top floats, but for while it is full screen.
#[test]
fn a_window_on_top_floats_but_while_full_screen() {
    assert_eq!(on_top_level(true, false), NSFloatingWindowLevel);
    assert_eq!(on_top_level(true, true), NSNormalWindowLevel);
    assert_eq!(on_top_level(false, false), NSNormalWindowLevel);
    assert_eq!(on_top_level(false, true), NSNormalWindowLevel);
    assert!(NSFloatingWindowLevel > NSNormalWindowLevel);
}

/// A floating window asks to be managed and to take part in the round,
/// and, resizable, to go full screen.
#[test]
fn a_floating_window_asks_for_mission_control_the_round_and_full_screen() {
    assert_eq!(
        floating_behavior(DEFAULT, true),
        MANAGED | IN_ROUND | FULL_SCREEN
    );
    assert_eq!(
        floating_behavior(DEFAULT, false),
        MANAGED | IN_ROUND,
        "one that can't be resized can't go full screen"
    );
}

/// Asking to go full screen, as every window that can be resized does, for
/// an app out of the Dock, leaves the rest of its behavior as it is.
#[test]
fn a_window_asks_for_full_screen_and_keeps_the_rest() {
    assert_eq!(full_screen_behavior(DEFAULT), FULL_SCREEN);
    let behavior = full_screen_behavior(TRANSIENT | ALL_SPACES);
    assert_eq!(behavior, FULL_SCREEN | TRANSIENT | ALL_SPACES);
    assert!(in_mission_control(
        NSNormalWindowLevel,
        full_screen_behavior(DEFAULT)
    ));
}

/// A floating window is neither transient nor stationary any more, and
/// keeps what else it had.
#[test]
fn a_floating_window_is_no_longer_left_out_and_keeps_the_rest() {
    let behavior = floating_behavior(TRANSIENT | STATIONARY | ALL_SPACES, false);
    assert_eq!(behavior, MANAGED | IN_ROUND | ALL_SPACES);
}

/// At the normal level a window is in Mission Control, unless it is
/// transient or stationary.
#[test]
fn a_window_at_the_normal_level_is_in_mission_control_unless_left_out() {
    assert!(in_mission_control(NSNormalWindowLevel, DEFAULT));
    assert!(in_mission_control(NSNormalWindowLevel, ALL_SPACES));
    assert!(!in_mission_control(NSNormalWindowLevel, TRANSIENT));
    assert!(!in_mission_control(NSNormalWindowLevel, STATIONARY));
}

/// Above the normal level a window is in Mission Control only where it
/// asks to be managed and to take part in the round, as a floating one
/// does.
#[test]
fn a_window_above_the_normal_level_is_in_mission_control_only_if_it_asks() {
    let floating = NSFloatingWindowLevel;
    assert!(!in_mission_control(floating, DEFAULT));
    assert!(!in_mission_control(floating, MANAGED));
    assert!(!in_mission_control(floating, IN_ROUND));
    assert!(in_mission_control(floating, MANAGED | IN_ROUND));
    for resizable in [true, false] {
        let behavior = floating_behavior(TRANSIENT, resizable);
        assert!(in_mission_control(floating, behavior));
        assert!(in_mission_control(NSNormalWindowLevel, behavior));
    }
}
