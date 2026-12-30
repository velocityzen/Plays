//! The settings on the Video pane: how the app decodes, filters and scales
//! video.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use super::Rgb;

/// How a picture fits into its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFit {
    /// Show the complete picture, with empty bars if necessary.
    Fit,
    /// Fill the block, and cut off the edges of the picture if necessary.
    Fill,
}

impl VideoFit {
    /// All values.
    pub const ALL: [Self; 2] = [Self::Fit, Self::Fill];

    /// Returns the name in the commands and in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Fill => "fill",
        }
    }

    /// Returns the other value.
    pub fn other(self) -> Self {
        match self {
            Self::Fit => Self::Fill,
            Self::Fill => Self::Fit,
        }
    }

    /// Returns the value with the name `key`, or `None` if there is none.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fit| fit.key() == key)
    }
}

/// How to enlarge a picture that is smaller than its block. This does not
/// affect a picture that is larger than its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Upscaling {
    /// Smooth. Each pixel of the screen is a mix of the video pixels around
    /// it.
    Smooth,
    /// Sharp. Each pixel of the video is a block, with an edge that is one
    /// screen pixel wide. All blocks look equally large.
    Sharp,
    /// Nearest pixel. Each pixel of the video is a block with a hard edge. If
    /// the scale is not a whole number, some blocks are one screen pixel
    /// larger.
    Nearest,
}

impl Upscaling {
    /// All values.
    pub const ALL: [Self; 3] = [Self::Smooth, Self::Sharp, Self::Nearest];

    /// Returns the name in the commands and in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Sharp => "sharp",
            Self::Nearest => "nearest",
        }
    }

    /// Returns the value with the name `key`, or `None` if there is none.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|upscaling| upscaling.key() == key)
    }

    /// Returns the next value in [`ALL`](Self::ALL), or the previous one if
    /// `back` is `true`. After the last value comes the first one.
    pub fn step(self, back: bool) -> Self {
        step(Self::ALL, self, back)
    }

    /// Returns the same value for GPUI.
    pub fn drawn(self) -> gpui::Upscaling {
        match self {
            Self::Smooth => gpui::Upscaling::Smooth,
            Self::Sharp => gpui::Upscaling::Sharp,
            Self::Nearest => gpui::Upscaling::Nearest,
        }
    }
}

/// The one of `all` after `at` (`back`, before it), the first after the last.
fn step<T: Copy + PartialEq>(all: [T; 3], at: T, back: bool) -> T {
    let at = all.iter().position(|each| *each == at).unwrap_or(0);
    all[(at + if back { all.len() - 1 } else { 1 }) % all.len()]
}

/// How much to smooth the edges of blocks. Old codecs leave visible blocks of
/// 8 × 8 pixels at a low bit rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deblocking {
    Off,
    /// A small change to the pixels next to each edge.
    Light,
    /// An average of three pixels on both sides of each edge, but only in
    /// areas without detail.
    Strong,
}

impl Deblocking {
    /// All values.
    pub const ALL: [Self; 3] = [Self::Off, Self::Light, Self::Strong];

    /// Returns the name in the commands and in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Strong => "strong",
        }
    }

    /// Returns the value with the name `key`, or `None` if there is none.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|deblocking| deblocking.key() == key)
    }

    /// Returns the next value in [`ALL`](Self::ALL), or the previous one if
    /// `back` is `true`. After the last value comes the first one.
    pub fn step(self, back: bool) -> Self {
        step(Self::ALL, self, back)
    }

    /// Returns the same value for the filter crate.
    pub fn filtered(self) -> filters::Deblock {
        match self {
            Self::Off => filters::Deblock::Off,
            Self::Light => filters::Deblock::Light,
            Self::Strong => filters::Deblock::Strong,
        }
    }

    /// Converts a value of the filter crate.
    pub fn of(deblock: filters::Deblock) -> Self {
        match deblock {
            filters::Deblock::Off => Self::Off,
            filters::Deblock::Light => Self::Light,
            filters::Deblock::Strong => Self::Strong,
        }
    }
}

/// How much to smooth the bands and patches in flat areas, such as a sky.
/// Codecs round the slow changes there to a few values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Debanding {
    Off,
    /// Smooths the smallest steps, which most bands have.
    Light,
    /// Smooths larger steps too, and faint texture with them.
    Strong,
}

impl Debanding {
    /// All values.
    pub const ALL: [Self; 3] = [Self::Off, Self::Light, Self::Strong];

    /// Returns the name in the commands and in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Strong => "strong",
        }
    }

    /// Returns the value with the name `key`, or `None` if there is none.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|debanding| debanding.key() == key)
    }

    /// Returns the next value in [`ALL`](Self::ALL), or the previous one if
    /// `back` is `true`. After the last value comes the first one.
    pub fn step(self, back: bool) -> Self {
        step(Self::ALL, self, back)
    }

    /// Returns the same value for the filter crate.
    pub fn filtered(self) -> filters::Deband {
        match self {
            Self::Off => filters::Deband::Off,
            Self::Light => filters::Deband::Light,
            Self::Strong => filters::Deband::Strong,
        }
    }

    /// Converts a value of the filter crate.
    pub fn of(deband: filters::Deband) -> Self {
        match deband {
            filters::Deband::Off => Self::Off,
            filters::Deband::Light => Self::Light,
            filters::Deband::Strong => Self::Strong,
        }
    }
}

/// What shows in the transparent areas of a video. For example, ProRes 4444
/// video can have them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transparency {
    /// A gray checkerboard, as in image editors.
    Checkerboard,
    /// The color in
    /// [`Settings::transparency_color`](super::Settings::transparency_color).
    Color,
    /// The windows and the desktop behind the window.
    SeeThrough,
}

/// The colors for [`Transparency::Color`], with their titles.
pub const TRANSPARENCY_COLORS: [(Rgb, &str); 6] = [
    (Rgb(0x000000), "Black"),
    (Rgb(0x808080), "Grey"),
    (Rgb(0xffffff), "White"),
    (Rgb(0x00b140), "Green"),
    (Rgb(0x0047bb), "Blue"),
    (Rgb(0xff00ff), "Magenta"),
];

/// The largest resolution for decoded video.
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
    /// Returns the limit for the shorter side of the picture in pixels, or
    /// `None` if there is no limit.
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

/// The range of the gamma settings.
pub const GAMMA_RANGE: RangeInclusive<f32> = 0.5..=2.0;

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
