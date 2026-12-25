//! The settings on the Appearance and Windows panes: the icon, the blocks
//! and what shows over them, and how windows float and go full screen.

use serde::{Deserialize, Serialize};

use super::Rgb;

/// The color of Plays' icon (`app::icon`): in the Dock and Finder on
/// macOS, in the desktop's launchers on Linux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconColor {
    /// The app's own, as it's built.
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
    /// The square's color at its top and two thirds of the way down, as
    /// macOS draws the icon, it the same below.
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

    /// The glyph's color: white, but dark on White.
    pub fn glyph(self) -> Rgb {
        match self {
            Self::White => Rgb(0x1c1c1e),
            _ => Rgb(0xffffff),
        }
    }
}

/// Which of several blocks in a window has the focus, in front: the one
/// shortcuts and the menu bar's commands go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockFocus {
    /// The one the mouse is over, or was last.
    UnderMouse,
    /// The one clicked last, or gone to from the keyboard, as a window is.
    Clicked,
}

/// How much of the name of the file it plays a block's top bar shows,
/// where there's room for it; a label the block was given shows as given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileNames {
    Full,
    /// Without its extension.
    NoExtension,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsVisibility {
    Always,
    OnHover,
}

/// How wide the controls' panel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsSize {
    /// As its block.
    Full,
    /// As its buttons need, in the middle of the block.
    Compact,
}

/// Which panels show over the video, each turned off to keep the picture
/// clear of it. Notes on what's wrong show whatever these say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverVideo {
    /// The seek bar and the buttons at the bottom.
    pub controls: bool,
    /// The file's name and the buttons at the top.
    pub top_bar: bool,
    /// The switcher: the reel a shortcut rolls to the track, speed, aspect
    /// ratio, crop or tone mapping picked.
    pub track_switcher: bool,
    /// What a shortcut changed, like the volume.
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

/// One of the panels over the video, as `OverVideo` has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Controls,
    TopBar,
    TrackSwitcher,
    Notes,
}

impl Panel {
    /// Every one, in the order settings and events list them.
    pub const ALL: [Self; 4] = [
        Self::Controls,
        Self::TopBar,
        Self::TrackSwitcher,
        Self::Notes,
    ];

    /// Its key, as settings and commands name it.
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

    /// Whether `over_video` shows it.
    pub fn shows(self, mut over_video: OverVideo) -> bool {
        *self.shown_in(&mut over_video)
    }
}

impl OverVideo {
    /// None shown.
    pub const NONE: Self = Self {
        controls: false,
        top_bar: false,
        track_switcher: false,
        notes: false,
    };

    /// The panels shown, by their keys.
    pub fn visible(self) -> Vec<&'static str> {
        Panel::ALL
            .into_iter()
            .filter(|panel| panel.shows(self))
            .map(Panel::key)
            .collect()
    }

    /// Whether each panel shows, in the order of `Panel::ALL`.
    pub fn shown(self) -> [bool; 4] {
        Panel::ALL.map(|panel| panel.shows(self))
    }

    /// Whether any panel shows: all of them are on, as one.
    pub fn any(self) -> bool {
        self != Self::NONE
    }

    /// The panels `visible` names, by their keys, shown, and the rest
    /// hidden.
    pub fn showing(visible: &[impl AsRef<str>]) -> Self {
        let mut showing = Self::NONE;
        for panel in Panel::ALL {
            *panel.shown_in(&mut showing) = visible.iter().any(|name| name.as_ref() == panel.key());
        }
        showing
    }

    /// With `panel` shown as `turn` has it, given whether it shows; or,
    /// for none, each panel shown, or each hidden, as `turn` has them,
    /// given whether any shows.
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

    /// As it is, but for `panel`, or with none every panel, as `from` has
    /// it.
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

    /// As it is, but for the panels `old` and `new` tell apart, which are
    /// as `new` has them: what a window or block shows as those it's in
    /// change.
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

/// Whether player windows stay above other apps' windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloatOnTop {
    Off,
    Always,
    /// Only a window with something playing in it.
    WhilePlaying,
}

impl FloatOnTop {
    /// `mode` turned on, or off, as `turn` has it, given whether it's on:
    /// off, only if it's the one on.
    pub fn switched(self, mode: Self, turn: impl FnOnce(bool) -> bool) -> Self {
        match (self == mode, turn(self == mode)) {
            (_, true) => mode,
            (true, false) => Self::Off,
            (false, false) => self,
        }
    }
}

/// How player windows go full screen, on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullScreen {
    /// In a Space of their own, as macOS has it.
    #[default]
    OwnSpace,
    /// Over their screen, leaving the other screens as they are.
    OverScreen,
}

impl FullScreen {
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
