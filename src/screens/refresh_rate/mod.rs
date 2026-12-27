//! Matches the refresh rate of a screen to the video in full screen on it.
//!
//! The setting is Settings → Video → Match refresh rate. The size, the scale
//! and the colors of the screen stay. Its own rate comes back when the video
//! leaves the screen, and when Plays ends, also in a crash.
//!
//! The systems differ:
//!
//! - On macOS, the change belongs to the app, and macOS takes it back when the
//!   app ends.
//! - On X11, RandR changes the screen. A process of its own (`guard`) takes
//!   the change back if Plays ends.
//! - On Wayland, this needs a compositor with wlr-output-management, such as
//!   Sway or Hyprland. The same process takes the change back. GNOME and KDE
//!   leave the rate to their own settings.
//!
//! A change takes half a second or more, so it does not run on the main
//! thread.

mod fitting;
#[cfg(target_os = "linux")]
pub mod guard;
mod matching;

use std::collections::BTreeMap;

use gpui::{App, Global};

pub use matching::Shows;

use super::Screen;
use matching::{Matching, System};

/// A screen with a window in full screen, and what counts in the window.
#[derive(Clone, PartialEq, Debug)]
pub struct Shown {
    pub screen: Screen,
    pub shows: Shows,
}

/// What finds the screen that gpui means.
trait Named: System {
    /// Returns the name that the system gives the screen, or `None` if it has
    /// none there. It is the same in each process.
    fn name(&mut self, screen: &Screen) -> Option<String>;
}

/// What the screens were last told to follow.
#[derive(Default)]
struct RefreshRates {
    shown: Vec<Shown>,
    work: Work,
}

impl Global for RefreshRates {}

enum Work {
    /// Nothing changes now.
    Rests(Box<Matching<Native>>),
    /// The screens change now, off the main thread, and follow this after it.
    Runs { next: Option<Vec<Shown>> },
}

impl Default for Work {
    fn default() -> Self {
        Self::Rests(Box::default())
    }
}

/// Gives each screen in `shown` the refresh rate for its video, and each other
/// screen its own rate.
///
/// This returns at once. The screens change in the background, one change
/// after the other. Changes that are already out of date by then are left out.
pub fn follow(shown: Vec<Shown>, cx: &mut App) {
    let last = cx.try_global::<RefreshRates>();
    if last.map_or(shown.is_empty(), |last| last.shown == shown) {
        return;
    }
    let rates = cx.default_global::<RefreshRates>();
    rates.shown.clone_from(&shown);
    match std::mem::replace(&mut rates.work, Work::Runs { next: None }) {
        Work::Rests(matching) => run(shown, matching, cx),
        Work::Runs { .. } => rates.work = Work::Runs { next: Some(shown) },
    }
}

/// Have the screens follow `shown`, and then what they were told meanwhile.
fn run(shown: Vec<Shown>, mut matching: Box<Matching<Native>>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let followed = cx.background_executor().spawn(async move {
            let system = &mut matching.system;
            let shown: BTreeMap<String, Shows> = shown
                .iter()
                .filter_map(|shown| Some((system.name(&shown.screen)?, shown.shows)))
                .collect();
            matching.follow(&shown);
            matching
        });
        let matching = followed.await;
        cx.update(|cx| {
            let rates = cx.default_global::<RefreshRates>();
            if let Work::Runs { next: Some(next) } = &mut rates.work {
                let next = std::mem::take(next);
                rates.work = Work::Runs { next: None };
                run(next, matching, cx);
            } else {
                rates.work = Work::Rests(matching);
            }
        })
        .ok();
    })
    .detach();
}

/// The refresh rates of a screen, for a smoke run.
#[cfg(feature = "smoke")]
pub struct Rates {
    pub now: f64,
    /// All rates with the same picture, `now` included.
    pub all: Vec<f64>,
}

/// Asks the system for the refresh rates of `screen`.
#[cfg(feature = "smoke")]
pub fn rates(screen: &Screen) -> Option<Rates> {
    let mut system: Native = Default::default();
    let name = system.name(screen)?;
    let modes = system.modes(&name)?;
    Some(Rates {
        now: modes.now.rate,
        all: modes.all.iter().map(|mode| mode.rate).collect(),
    })
}

/// Whether the refresh rate of a screen can change here.
struct Possible(bool);

impl Global for Possible {}

/// Finds out whether the refresh rate of a screen can change here.
///
/// On Wayland, this asks the compositor in the background.
pub fn watch(cx: &mut App) {
    if let Some(possible) = Native::possible_here() {
        cx.set_global(Possible(possible));
        return;
    }
    cx.set_global(Possible(false));
    cx.spawn(async move |cx| {
        let asked = cx
            .background_executor()
            .spawn(async { Native::ask_possible() });
        if asked.await {
            cx.update(|cx| {
                cx.set_global(Possible(true));
                cx.refresh_windows();
            })
            .ok();
        }
    })
    .detach();
}

/// Returns `true` if the refresh rate of a screen can change here.
///
/// It is `false` on Wayland until the compositor tells that it can.
pub fn is_possible(cx: &App) -> bool {
    cx.try_global::<Possible>()
        .is_none_or(|possible| possible.0)
}

#[cfg(all(target_os = "macos", not(test)))]
use macos::Native;
#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
#[cfg_attr(test, allow(dead_code))]
mod macos;

#[cfg(all(target_os = "linux", not(test)))]
use linux::Native;
#[cfg(target_os = "linux")]
#[path = "mod+linux.rs"]
#[cfg_attr(test, allow(dead_code))]
mod linux;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(test)]
use hooks::Fake as Native;
#[cfg(test)]
#[path = "tests/mod_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
mod tests;
