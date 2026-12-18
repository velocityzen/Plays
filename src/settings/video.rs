//! The settings on the Video pane: how video is scaled, filtered and
//! decoded.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use super::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFit {
    /// Show the whole picture, letterboxed.
    Fit,
    /// Fill the block, cropping the edges.
    Fill,
}

impl VideoFit {
    pub const ALL: [Self; 2] = [Self::Fit, Self::Fill];

    /// What commands and the settings file call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Fill => "fill",
        }
    }

    /// The other way.
    pub fn other(self) -> Self {
        match self {
            Self::Fit => Self::Fill,
            Self::Fill => Self::Fit,
        }
    }

    /// The one commands call `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fit| fit.key() == key)
    }
}

/// How a picture drawn bigger than the video is scaled up: softly, or in
/// blocks, as pixel art wants. One drawn smaller is mixed smoothly
/// whichever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Upscaling {
    /// Each screen pixel mixed from the video's pixels around it.
    Smooth,
    /// Each of the video's pixels a block, its edges mixed over a screen
    /// pixel, so blocks look as wide as each other at any size.
    Sharp,
    /// Each of the video's pixels a block with hard edges, some a screen
    /// pixel wider than others where the size isn't a whole multiple.
    Nearest,
}

impl Upscaling {
    pub const ALL: [Self; 3] = [Self::Smooth, Self::Sharp, Self::Nearest];

    /// What commands and the settings file call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Sharp => "sharp",
            Self::Nearest => "nearest",
        }
    }

    /// The one commands call `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|upscaling| upscaling.key() == key)
    }

    /// The next of `ALL` (`back`, the one before), the first after the
    /// last.
    pub fn step(self, back: bool) -> Self {
        let at = Self::ALL.iter().position(|each| *each == self).unwrap_or(0);
        let count = Self::ALL.len();
        let next = if back { at + count - 1 } else { at + 1 };
        Self::ALL[next % count]
    }

    /// As gpui draws it.
    pub fn drawn(self) -> gpui::Upscaling {
        match self {
            Self::Smooth => gpui::Upscaling::Smooth,
            Self::Sharp => gpui::Upscaling::Sharp,
            Self::Nearest => gpui::Upscaling::Nearest,
        }
    }
}

/// How hard the edges are smoothed of the 8 × 8 blocks older codecs leave
/// at low bitrates, as video's decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deblocking {
    Off,
    /// The samples either side of an edge nudged together.
    Light,
    /// Three samples either side averaged, where both sides are flat.
    Strong,
}

impl Deblocking {
    pub const ALL: [Self; 3] = [Self::Off, Self::Light, Self::Strong];

    /// What commands and the settings file call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Strong => "strong",
        }
    }

    /// The one commands call `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|deblocking| deblocking.key() == key)
    }

    /// The next of `ALL` (`back`, the one before), the first after the
    /// last.
    pub fn step(self, back: bool) -> Self {
        let at = Self::ALL.iter().position(|each| *each == self).unwrap_or(0);
        let count = Self::ALL.len();
        let next = if back { at + count - 1 } else { at + 1 };
        Self::ALL[next % count]
    }

    /// As frames are filtered by it.
    pub fn filtered(self) -> filters::Deblock {
        match self {
            Self::Off => filters::Deblock::Off,
            Self::Light => filters::Deblock::Light,
            Self::Strong => filters::Deblock::Strong,
        }
    }

    /// The one frames are filtered by as `deblock` says.
    pub fn of(deblock: filters::Deblock) -> Self {
        match deblock {
            filters::Deblock::Off => Self::Off,
            filters::Deblock::Light => Self::Light,
            filters::Deblock::Strong => Self::Strong,
        }
    }
}

/// What shows where video is see-through, as ProRes 4444 can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transparency {
    /// A grey checkerboard, as image editors show it.
    Checkerboard,
    /// `transparency_color`.
    Color,
    /// What's behind the window, the window see-through there.
    SeeThrough,
}

/// The colors the transparency setting offers, with their names.
pub const TRANSPARENCY_COLORS: [(Rgb, &str); 6] = [
    (Rgb(0x000000), "Black"),
    (Rgb(0x808080), "Grey"),
    (Rgb(0xffffff), "White"),
    (Rgb(0x00b140), "Green"),
    (Rgb(0x0047bb), "Blue"),
    (Rgb(0xff00ff), "Magenta"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaxResolution {
    Original,
    P2160,
    P1080,
    P720,
    P480,
}

impl MaxResolution {
    pub fn short_side(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P2160 => Some(2160),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

/// The gamma the settings offer.
pub const GAMMA_RANGE: RangeInclusive<f32> = 0.5..=2.0;

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
