//! How subtitles look and where they go, as Plays' settings have it.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleWeight {
    Regular,
    Medium,
    Bold,
}

impl SubtitleWeight {
    pub fn value(self) -> f32 {
        match self {
            Self::Regular => 400.0,
            Self::Medium => 500.0,
            Self::Bold => 700.0,
        }
    }
}

/// What sets subtitle text off from the picture behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleEdge {
    None,
    Outline,
    Shadow,
}

/// What subtitle text is placed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleArea {
    /// The picture, so text stays on it.
    Picture,
    /// The whole block, so text can go in the bars around a letterboxed picture.
    Block,
}

/// A color, written as `"#rrggbb"` in the settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u32);

impl Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("#{:06x}", self.0 & 0xff_ffff))
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let trimmed = text.trim();
        let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
        // Six digits, and only digits: `from_str_radix` takes a sign too.
        let digits = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        match u32::from_str_radix(hex, 16) {
            Ok(value) if digits => Ok(Rgb(value)),
            _ => Err(serde::de::Error::custom(format!(
                "{text:?} isn't a color like \"#ffcc00\""
            ))),
        }
    }
}

/// The colors the subtitle settings offer, with their names.
pub const SUBTITLE_COLORS: [(Rgb, &str); 8] = [
    (Rgb(0xffffff), "White"),
    (Rgb(0xffd60a), "Yellow"),
    (Rgb(0x30d158), "Green"),
    (Rgb(0x64d2ff), "Cyan"),
    (Rgb(0x0a84ff), "Blue"),
    (Rgb(0xbf5af2), "Magenta"),
    (Rgb(0xff453a), "Red"),
    (Rgb(0x000000), "Black"),
];

/// How subtitles look and where they go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    /// ASS and SSA subtitles look and go as their files say, rather than
    /// as the rest of the style does.
    pub file_styles: bool,
    /// A font family; empty for the system's own. Also for ASS and SSA
    /// subtitles in a font that isn't installed.
    pub font: String,
    pub weight: SubtitleWeight,
    /// Relative to the standard size, which is 5% of the picture's height.
    pub size: f32,
    pub color: Rgb,
    pub edge: SubtitleEdge,
    pub edge_color: Rgb,
    pub background: Rgb,
    /// 0 for no background.
    pub background_opacity: f32,
    pub area: SubtitleArea,
    /// How far above the bottom of the area text at the bottom sits, as a
    /// fraction of the area's height: the lowest any subtitles go, but ASS
    /// and SSA in their files' styles.
    pub position: f32,
}

pub const SUBTITLE_SIZE_RANGE: RangeInclusive<f32> = 0.5..=2.0;
pub const SUBTITLE_POSITION_RANGE: RangeInclusive<f32> = 0.0..=0.4;

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            file_styles: true,
            font: String::new(),
            weight: SubtitleWeight::Medium,
            size: 1.0,
            color: Rgb(0xffffff),
            edge: SubtitleEdge::Outline,
            edge_color: Rgb(0x000000),
            background: Rgb(0x000000),
            background_opacity: 0.0,
            area: SubtitleArea::Picture,
            position: 0.04,
        }
    }
}

impl SubtitleStyle {
    /// The style with every number in its range, whatever the file says.
    pub fn clamped(&self) -> Self {
        let clamp = |value: f32, range: RangeInclusive<f32>, default: f32| {
            if value.is_finite() {
                value.clamp(*range.start(), *range.end())
            } else {
                default
            }
        };
        let default = Self::default();
        Self {
            size: clamp(self.size, SUBTITLE_SIZE_RANGE, default.size),
            background_opacity: clamp(self.background_opacity, 0.0..=1.0, 0.0),
            position: clamp(self.position, SUBTITLE_POSITION_RANGE, default.position),
            ..self.clone()
        }
    }
}

#[cfg(test)]
#[path = "tests/style.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/style_properties.rs"]
mod properties;
