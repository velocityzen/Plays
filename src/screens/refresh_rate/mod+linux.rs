//! The refresh rates of screens on Linux: with RandR on X11, and with
//! wlr-output-management on Wayland.
//!
//! Neither undoes a change when the app that made it ends. [`guard`] does this
//! in a process of its own.

use super::fitting::{Mode, Modes};
use super::guard::Guard;
use super::matching::{AllChanged, System};
use super::{Named, wayland, x11};
use crate::screens::{Screen, placed_by_compositor};

/// The screens of X11 or Wayland, and the process that changes them back.
pub struct Native {
    screens: Screens,
    guard: Guard,
}

impl Default for Native {
    fn default() -> Self {
        Self {
            screens: Screens::here(),
            guard: Guard::default(),
        }
    }
}

impl Native {
    /// Returns `true` on X11, and `None` on Wayland, where the compositor must
    /// be asked.
    pub fn possible_here() -> Option<bool> {
        (!placed_by_compositor()).then_some(true)
    }

    /// Asks the compositor whether it lets apps change its screens. This waits
    /// for the answer.
    pub fn ask_possible() -> bool {
        wayland::Screens::default().are_there()
    }
}

/// The screens as the display server has them. Each connects when it is first
/// asked.
pub enum Screens {
    X11(Box<x11::Screens>),
    Wayland(wayland::Screens),
}

impl Screens {
    /// The screens of the display server that gpui uses.
    pub fn here() -> Self {
        if placed_by_compositor() {
            Self::Wayland(wayland::Screens::default())
        } else {
            Self::X11(Box::default())
        }
    }
}

impl System for Screens {
    fn modes(&mut self, screen: &str) -> Option<Modes> {
        match self {
            Self::X11(screens) => screens.modes(screen),
            Self::Wayland(screens) => screens.modes(screen),
        }
    }

    fn set(&mut self, screen: &str, mode: Mode) -> Result<(), String> {
        match self {
            Self::X11(screens) => screens.set(screen, mode),
            Self::Wayland(screens) => screens.set(screen, mode),
        }
    }
}

impl System for Native {
    fn modes(&mut self, screen: &str) -> Option<Modes> {
        self.screens.modes(screen)
    }

    fn set(&mut self, screen: &str, mode: Mode) -> Result<(), String> {
        self.screens.set(screen, mode)
    }

    fn keep(&mut self, changed: &AllChanged) {
        self.guard.keep(changed);
    }
}

impl Named for Native {
    fn name(&mut self, screen: &Screen) -> Option<String> {
        match &mut self.screens {
            Screens::X11(screens) => screens.name(screen.id),
            Screens::Wayland(screens) => screens.name(&screen.name),
        }
    }
}
