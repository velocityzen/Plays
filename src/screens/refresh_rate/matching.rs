//! Changes the refresh rates of the screens, and changes them back.
//!
//! This part does not know the system or gpui. It asks a [`System`] for the
//! modes of a screen and has it set one.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::fitting::{Mode, Modes, choose};

/// What a screen shows in full screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shows {
    /// A video with this number of frames per second.
    Video(f64),
    /// Something that is not known yet, such as a file that opens now. The
    /// screen stays as it is.
    Unknown,
    /// Nothing that needs a rate, such as several videos at a time. The screen
    /// has its own rate.
    Nothing,
}

/// A screen that Plays changed.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Changed {
    /// The mode that it had before.
    pub own: Mode,
    /// The mode that Plays set.
    pub set: Mode,
}

/// The screens that Plays changed, by the name that the system gives them.
pub type AllChanged = BTreeMap<String, Changed>;

/// How a system tells and sets the modes of a screen.
pub trait System {
    /// Returns the modes of a screen, or `None` if it is not connected or
    /// cannot tell them.
    fn modes(&mut self, screen: &str) -> Option<Modes>;

    /// Sets the mode of a screen. An error is a text for the log.
    fn set(&mut self, screen: &str, mode: Mode) -> Result<(), String>;

    /// Learns which screens must change back if Plays ends without doing so,
    /// as in a crash.
    fn keep(&mut self, _changed: &AllChanged) {}
}

/// The state of all screens that Plays changed.
#[derive(Default)]
pub struct Matching<S> {
    pub system: S,
    changed: AllChanged,
    /// The modes that a screen did not take, which are not tried again while
    /// it shows something in full screen.
    refused: BTreeMap<String, Vec<u64>>,
}

impl<S: System> Matching<S> {
    /// Gives each screen in `shown` the rate for its video, and each other
    /// screen the rate that it had before.
    pub fn follow(&mut self, shown: &BTreeMap<String, Shows>) {
        self.refused.retain(|screen, _| shown.contains_key(screen));
        let screens: BTreeSet<String> =
            (self.changed.keys()).chain(shown.keys()).cloned().collect();
        for screen in screens {
            self.follow_screen(&screen, shown.get(&screen).copied());
        }
    }

    fn follow_screen(&mut self, screen: &str, shows: Option<Shows>) {
        let Some(mut modes) = self.system.modes(screen) else {
            // Gone: it comes back as the system has it.
            self.forget(screen);
            return;
        };
        // Someone else changed it since, whose choice it is now.
        if (self.changed.get(screen)).is_some_and(|changed| changed.set.id != modes.now.id) {
            self.forget(screen);
        }
        let own = (self.changed.get(screen)).map_or(modes.now, |changed| changed.own);
        let frame_rate = match shows {
            Some(Shows::Unknown) => return,
            Some(Shows::Video(frame_rate)) => frame_rate,
            Some(Shows::Nothing) | None => return self.change_back(screen, modes.now, own),
        };
        // Each one that the screen refuses leaves the next best.
        loop {
            let refused = self.refused.get(screen);
            (modes.all).retain(|mode| refused.is_none_or(|refused| !refused.contains(&mode.id)));
            let set = choose(&modes, own, frame_rate);
            if set.id == own.id {
                return self.change_back(screen, modes.now, own);
            }
            if set.id == modes.now.id || self.change(screen, Changed { own, set }) {
                return;
            }
        }
    }

    /// Sets the mode, and returns `true` if the screen took it.
    fn change(&mut self, screen: &str, to: Changed) -> bool {
        // Kept before it is set, so that nothing is lost in between.
        let before = self.changed.insert(screen.to_owned(), to);
        self.system.keep(&self.changed);
        let rate = to.set.rate;
        let Err(err) = self.system.set(screen, to.set) else {
            log::info!("screen {screen}: {rate:.3} Hz for its video");
            return true;
        };
        log::warn!("screen {screen}: can't refresh at {rate:.3} Hz: {err}");
        match before {
            Some(before) => self.changed.insert(screen.to_owned(), before),
            None => self.changed.remove(screen),
        };
        self.system.keep(&self.changed);
        (self.refused.entry(screen.to_owned()).or_default()).push(to.set.id);
        false
    }

    /// Sets the mode that the screen had before Plays changed it. If that
    /// fails, the next change tries again.
    fn change_back(&mut self, screen: &str, now: Mode, own: Mode) {
        if now.id != own.id {
            if let Err(err) = self.system.set(screen, own) {
                log::warn!(
                    "screen {screen}: can't go back to {:.3} Hz: {err}",
                    own.rate
                );
                return;
            }
            log::info!("screen {screen}: back at {:.3} Hz", own.rate);
        }
        self.forget(screen);
    }

    /// Leave the screen as it is from now on.
    fn forget(&mut self, screen: &str) {
        if self.changed.remove(screen).is_some() {
            self.system.keep(&self.changed);
        }
    }
}

/// Changes all screens in `changed` back. A screen that someone else changed
/// since stays as it is.
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
pub fn change_all_back(changed: &AllChanged, system: &mut impl System) {
    for (screen, changed) in changed {
        let now = system.modes(screen).map(|modes| modes.now.id);
        if now != Some(changed.set.id) {
            continue;
        }
        if let Err(err) = system.set(screen, changed.own) {
            let rate = changed.own.rate;
            log::warn!("screen {screen}: can't go back to {rate:.3} Hz: {err}");
        }
    }
}

#[cfg(test)]
#[path = "tests/matching.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/matching_properties.rs"]
mod properties;
