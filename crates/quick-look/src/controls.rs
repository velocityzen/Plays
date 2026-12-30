//! When a preview plays by itself, and when its controls show.

use std::time::{Duration, Instant};

/// How long the controls stay after the pointer rests or leaves.
pub const LINGER: Duration = Duration::from_secs(2);

/// The modes of a preview in the panel, which the space key opens: in its
/// window, and on the full screen. A view in the window of an app has mode 0,
/// and a small view, as in the columns of Finder, has mode 1.
const PANEL: i32 = 5;
const FULL_SCREEN: i32 = 3;
/// The width that the panel gives a preview at least.
const PANEL_WIDTH: f64 = 360.0;

/// Returns `true` if a preview plays as soon as it shows, in Quick Look's mode
/// `mode`, and `width` points wide.
///
/// Only the panel plays, also on the full screen. In the columns of a Finder
/// window, a file would play each time that the user selects it. If the mode
/// is not known, the width decides.
pub fn plays_by_itself(mode: Option<i32>, width: f64) -> bool {
    mode.map_or(width >= PANEL_WIDTH, |mode| {
        matches!(mode, PANEL | FULL_SCREEN)
    })
}

/// Where a preview is.
///
/// Quick Look tells a preview when it shows it. If the panel then shows the
/// file of another extension, Quick Look says nothing, and it keeps the window
/// of the preview, which still counts as visible. But the window then has the
/// level of a normal window. In the panel, it has the level of the panel,
/// which floats above all other windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// Quick Look does not show it, or prepares it in advance.
    #[default]
    Away,
    /// Quick Look shows it, and it is not in the panel. It is in a window of
    /// an app, or the panel does not have it yet.
    Shown,
    /// In the panel.
    Panel,
    /// The panel shows another file and keeps this preview, for when the user
    /// comes back.
    Left,
}

/// How a preview moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Into the panel.
    In,
    /// Out of the panel.
    Out,
}

impl Place {
    /// Returns `true` if the user can see the preview.
    pub fn is_shown(self) -> bool {
        matches!(self, Self::Shown | Self::Panel)
    }

    /// Returns the place of a preview whose window has the level `level` now,
    /// and how it moved there.
    pub fn at_level(self, level: isize) -> (Self, Option<Move>) {
        match (self, level > 0) {
            (Self::Shown | Self::Left, true) => (Self::Panel, Some(Move::In)),
            (Self::Panel, false) => (Self::Left, Some(Move::Out)),
            _ => (self, None),
        }
    }
}

/// Decides when the controls over a video show.
///
/// They show while the video is paused, while the pointer is over them or in
/// one of their menus, and for a short time after the pointer moved.
///
/// The panel with the volume is open from a click on its button to the next
/// one. It also closes when the user leaves the controls alone, even if the
/// video is paused.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    /// When the pointer last moved over the preview.
    moved: Instant,
    pointer: Pointer,
    /// Whether the panel with the volume is open.
    has_volume: bool,
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    /// Over the controls, or over the panel with the volume.
    Controls,
    /// Over the picture, or outside the preview.
    Elsewhere,
    /// In an open menu of the controls.
    Menu,
}

impl Fade {
    /// Creates the state for a preview that opens at `now`. The controls show
    /// for a short time first.
    pub fn new(now: Instant) -> Self {
        Self {
            moved: now,
            pointer: Pointer::Elsewhere,
            has_volume: false,
        }
    }

    /// Reports that the pointer moved at `now`, and where it is.
    ///
    /// While a menu is open, only [`menu_closed`](Self::menu_closed) changes
    /// the place.
    pub fn pointer_moved(&mut self, pointer: Pointer, now: Instant) {
        self.has_volume = self.is_volume_shown(now);
        self.moved = now;
        if self.pointer != Pointer::Menu {
            self.pointer = pointer;
        }
    }

    /// Reports that the pointer left the preview.
    pub fn pointer_left(&mut self) {
        if self.pointer != Pointer::Menu {
            self.pointer = Pointer::Elsewhere;
        }
    }

    /// Reports that a menu of the controls opened. The panel with the volume
    /// closes.
    pub fn menu_opened(&mut self) {
        self.has_volume = false;
        self.pointer = Pointer::Menu;
    }

    /// Reports that the menu closed at `now`.
    pub fn menu_closed(&mut self, now: Instant) {
        self.moved = now;
        self.pointer = Pointer::Elsewhere;
    }

    /// Opens the panel with the volume at `now`, or closes it. It opens without
    /// a pointer too, for example with VoiceOver.
    pub fn toggle_volume(&mut self, now: Instant) {
        self.has_volume = !self.is_volume_shown(now);
        self.moved = now;
    }

    /// Closes the panel with the volume.
    pub fn close_volume(&mut self) {
        self.has_volume = false;
    }

    /// Reports that the user changed the volume at `now`.
    pub fn volume_changed(&mut self, now: Instant) {
        self.moved = now;
    }

    /// Returns `true` if the panel with the volume shows at `now`.
    pub fn is_volume_shown(&self, now: Instant) -> bool {
        self.has_volume && self.is_in_use(now)
    }

    /// Returns `true` if the controls show at `now`.
    pub fn is_shown(&self, playing: bool, now: Instant) -> bool {
        !playing || self.is_in_use(now)
    }

    /// Whether the pointer is over the controls at `now`, or moved a short time
    /// ago.
    fn is_in_use(&self, now: Instant) -> bool {
        self.pointer != Pointer::Elsewhere || now.saturating_duration_since(self.moved) < LINGER
    }
}

#[cfg(test)]
#[path = "tests/controls.rs"]
mod tests;
