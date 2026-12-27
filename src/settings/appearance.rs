//! The settings on the Appearance and Windows panes: the icon, the look of the
//! blocks, the panels over the video, and the behavior of windows.

use serde::{Deserialize, Serialize};

use super::Rgb;

/// The color of the app icon. macOS shows it in the Dock and the Finder, and
/// Linux shows it in the launchers of the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconColor {
    /// The original color of the app.
    #[default]
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Grey,
    Black,
    White,
}

impl IconColor {
    /// Returns the two colors of the background: the one at the top, and the
    /// one at two thirds of the height. Below that, the color does not change.
    pub fn gradient(self) -> (Rgb, Rgb) {
        let (top, bottom) = match self {
            Self::Pink => (0xff008a, 0xff005e),
            Self::Red => (0xff605b, 0xff0a19),
            Self::Orange => (0xffac00, 0xff8400),
            Self::Yellow => (0xffca00, 0xffbe00),
            Self::Green => (0x00e47c, 0x00ca48),
            Self::Blue => (0x00a6ff, 0x007cff),
            Self::Purple => (0xe078ff, 0xbe4ae5),
            Self::Grey => (0xb5b5ba, 0x8f8f95),
            Self::Black => (0x505052, 0x1c1c1f),
            Self::White => (0xfafafa, 0xe9e8e9),
        };
        (Rgb(top), Rgb(bottom))
    }

    /// Returns the color of the symbol on the icon. It is white, or dark on
    /// the white icon.
    pub fn glyph(self) -> Rgb {
        match self {
            Self::White => Rgb(0x1c1c1e),
            _ => Rgb(0xffffff),
        }
    }
}

/// The rule that decides which block of a window has the focus. Shortcuts and
/// the commands of the menu bar go to this block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockFocus {
    /// The block under the mouse. If the mouse leaves the window, the last
    /// block keeps the focus.
    UnderMouse,
    /// The block that the user last clicked, or selected with the keyboard.
    Clicked,
}

/// How the top bar of a block shows the name of its file. A label of the block
/// always shows without changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileNames {
    Full,
    /// The name without its extension.
    NoExtension,
    Off,
}

/// When the controls of a block are visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsVisibility {
    Always,
    OnHover,
}

/// The width of the panel with the controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsSize {
    /// The width of the block.
    Full,
    /// Only the width that the buttons need, in the middle of the block.
    Compact,
}

/// The panels that show over the video.
///
/// The user can turn off each panel to see more of the picture. Error messages
/// always show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverVideo {
    /// Whether the seek bar and the buttons at the bottom show.
    pub controls: bool,
    /// Whether the name of the file and the buttons at the top show.
    pub top_bar: bool,
    /// Whether the switcher shows. It is the list that a shortcut opens to
    /// select a track, a speed, an aspect ratio, a crop or a tone mapping.
    pub track_switcher: bool,
    /// Whether short messages about changes show, for example a new volume.
    pub notes: bool,
}

impl Default for OverVideo {
    fn default() -> Self {
        Self {
            controls: true,
            top_bar: true,
            track_switcher: true,
            notes: true,
        }
    }
}

/// One of the panels over the video. Each one is a field of [`OverVideo`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Controls,
    TopBar,
    TrackSwitcher,
    Notes,
}

impl Panel {
    /// All panels, in the order of the settings and the events.
    pub const ALL: [Self; 4] = [
        Self::Controls,
        Self::TopBar,
        Self::TrackSwitcher,
        Self::Notes,
    ];

    /// Returns the name of the panel in the settings and the commands.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Controls => "controls",
            Self::TopBar => "top_bar",
            Self::TrackSwitcher => "track_switcher",
            Self::Notes => "notes",
        }
    }

    /// Whether it shows, in `over_video`.
    fn shown_in(self, over_video: &mut OverVideo) -> &mut bool {
        match self {
            Self::Controls => &mut over_video.controls,
            Self::TopBar => &mut over_video.top_bar,
            Self::TrackSwitcher => &mut over_video.track_switcher,
            Self::Notes => &mut over_video.notes,
        }
    }

    /// Returns `true` if this panel shows in `over_video`.
    pub fn shows(self, mut over_video: OverVideo) -> bool {
        *self.shown_in(&mut over_video)
    }
}

impl OverVideo {
    /// No panels.
    pub const NONE: Self = Self {
        controls: false,
        top_bar: false,
        track_switcher: false,
        notes: false,
    };

    /// Returns the keys of the panels that show.
    pub fn visible(self) -> Vec<&'static str> {
        Panel::ALL
            .into_iter()
            .filter(|panel| panel.shows(self))
            .map(Panel::key)
            .collect()
    }

    /// Returns whether each panel shows, in the order of [`Panel::ALL`].
    pub fn shown(self) -> [bool; 4] {
        Panel::ALL.map(|panel| panel.shows(self))
    }

    /// Returns `true` if at least one panel shows.
    pub fn any(self) -> bool {
        self != Self::NONE
    }

    /// Creates a value in which only the panels with the keys in `visible`
    /// show.
    pub fn showing(visible: &[impl AsRef<str>]) -> Self {
        let mut showing = Self::NONE;
        for panel in Panel::ALL {
            *panel.shown_in(&mut showing) = visible.iter().any(|name| name.as_ref() == panel.key());
        }
        showing
    }

    /// Shows or hides `panel`, or all panels if it is `None`.
    ///
    /// `turn` gets the current state and returns the new one. For all panels,
    /// the current state is `true` if at least one of them shows.
    #[must_use]
    pub fn switched(mut self, panel: Option<Panel>, turn: impl FnOnce(bool) -> bool) -> Self {
        match panel {
            Some(panel) => {
                let shown = panel.shown_in(&mut self);
                *shown = turn(*shown);
                self
            }
            None if turn(self.any()) => Self::default(),
            None => Self::NONE,
        }
    }

    /// Copies the state of `panel` from `from`, or of all panels if it is
    /// `None`.
    #[must_use]
    pub fn with(mut self, panel: Option<Panel>, from: Self) -> Self {
        match panel {
            Some(panel) => {
                *panel.shown_in(&mut self) = panel.shows(from);
                self
            }
            None => from,
        }
    }

    /// Copies the panels that are different in `old` and `new` from `new`, and
    /// keeps the others.
    ///
    /// A window or a block uses this when the settings above it change, so
    /// that its own choices stay.
    #[must_use]
    pub fn follow(self, old: Self, new: Self) -> Self {
        let pick = |own, old, new| if old == new { own } else { new };
        Self {
            controls: pick(self.controls, old.controls, new.controls),
            top_bar: pick(self.top_bar, old.top_bar, new.top_bar),
            track_switcher: pick(self.track_switcher, old.track_switcher, new.track_switcher),
            notes: pick(self.notes, old.notes, new.notes),
        }
    }
}

/// Whether player windows stay above the windows of other apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloatOnTop {
    Off,
    Always,
    /// A window stays above only while something plays in it.
    WhilePlaying,
}

impl FloatOnTop {
    /// Turns `mode` on or off, and returns the new value.
    ///
    /// `turn` gets whether `mode` is on now, and returns the new state. If
    /// `mode` is off and stays off, the value does not change.
    pub fn switched(self, mode: Self, turn: impl FnOnce(bool) -> bool) -> Self {
        match (self == mode, turn(self == mode)) {
            (_, true) => mode,
            (true, false) => Self::Off,
            (false, false) => self,
        }
    }
}

/// How player windows go full screen on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullScreen {
    /// In a separate Space, which is the standard way of macOS.
    #[default]
    OwnSpace,
    /// Over the current screen. The other screens do not change.
    OverScreen,
}

impl FullScreen {
    /// Returns the same value for GPUI.
    pub fn style(self) -> gpui::FullscreenStyle {
        match self {
            Self::OwnSpace => gpui::FullscreenStyle::OwnSpace,
            Self::OverScreen => gpui::FullscreenStyle::OverDisplay,
        }
    }
}

#[cfg(test)]
#[path = "tests/appearance.rs"]
mod tests;
