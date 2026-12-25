//! Plays: a window kept above other apps' windows, which macOS still shows
//! in Mission Control and in ⌘`'s round of the app's windows, and lets go
//! full screen (see PLAYS.md).

use super::NSNormalWindowLevel;
use cocoa::{appkit::NSWindowCollectionBehavior, foundation::NSInteger};

/// The level of windows kept on top.
#[allow(non_upper_case_globals)]
pub(in crate::platform::mac) const NSFloatingWindowLevel: NSInteger = 3;

/// The level a window goes to: floating while it is kept on top, but at
/// the normal level while it is full screen, so it can go full screen and
/// come back.
pub(super) fn on_top_level(on_top: bool, full_screen: bool) -> NSInteger {
    if on_top && !full_screen {
        NSFloatingWindowLevel
    } else {
        NSNormalWindowLevel
    }
}

/// The collection behavior of a window raised above the normal
/// level, from the one it has. macOS gives a window at the normal level a
/// place in Mission Control and in ⌘`'s round of the app's windows, and
/// lets it go full screen, but one above it none of these unless it asks:
/// it asks to be managed (so neither transient nor stationary), to take
/// part in the round, and, `resizable`, to go full screen.
pub(super) fn floating_behavior(
    behavior: NSWindowCollectionBehavior,
    resizable: bool,
) -> NSWindowCollectionBehavior {
    let left_out = NSWindowCollectionBehavior::NSWindowCollectionBehaviorTransient
        | NSWindowCollectionBehavior::NSWindowCollectionBehaviorStationary;
    let mut behavior = (behavior - left_out)
        | NSWindowCollectionBehavior::NSWindowCollectionBehaviorManaged
        | NSWindowCollectionBehavior::NSWindowCollectionBehaviorParticipatesInCycle;
    if resizable {
        behavior = full_screen_behavior(behavior);
    }
    behavior
}

/// The collection behavior of a window that asks to go full screen, from the
/// one it has. macOS lets one at the normal level go without asking, but not
/// where the app is out of the Dock (`App::set_in_dock`).
pub(super) fn full_screen_behavior(
    behavior: NSWindowCollectionBehavior,
) -> NSWindowCollectionBehavior {
    behavior | NSWindowCollectionBehavior::NSWindowCollectionBehaviorFullScreenPrimary
}

/// Whether Mission Control shows a window at `level` with `behavior`, and
/// ⌘` goes to it among the app's windows: at the normal level, unless it
/// is transient or stationary; at any level, where it asks to be managed
/// and to take part in the round.
pub(super) fn in_mission_control(level: NSInteger, behavior: NSWindowCollectionBehavior) -> bool {
    let asked = NSWindowCollectionBehavior::NSWindowCollectionBehaviorManaged
        | NSWindowCollectionBehavior::NSWindowCollectionBehaviorParticipatesInCycle;
    let left_out = NSWindowCollectionBehavior::NSWindowCollectionBehaviorTransient
        | NSWindowCollectionBehavior::NSWindowCollectionBehaviorStationary;
    let normal = level == NSNormalWindowLevel && !behavior.intersects(left_out);
    normal || behavior.contains(asked)
}

#[cfg(test)]
#[path = "tests/on_top.rs"]
mod tests;
