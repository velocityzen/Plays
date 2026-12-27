//! The look and the place of subtitles, as the settings of a player give them.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The weight of the font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleWeight {
    /// Weight 400.
    Regular,
    /// Weight 500, which is the default.
    Medium,
    /// Weight 700.
    Bold,
}

impl SubtitleWeight {
    /// Returns the weight as a number, for example 400 for `Regular`.
    pub fn value(self) -> f32 {
        match self {
            Self::Regular => 400.0,
            Self::Medium => 500.0,
            Self::Bold => 700.0,
        }
    }
}

/// What separates the text from the picture behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleEdge {
    /// Nothing around the letters.
    None,
    /// An outline around the letters, which is the default.
    Outline,
    /// A shadow below and to the right of the letters.
    Shadow,
}

/// The area in which the text is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleArea {
    /// The picture, which is the default. The text always stays on it.
    Picture,
    /// The whole view, so that the text can use the black bars around the
    /// picture.
    Block,
}

/// A color as `0xRRGGBB`.
///
/// It is serialized as a string of the form `"#rrggbb"`.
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

/// Colors that a settings view can offer, with their English names.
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

/// How subtitles look, and where they go on the picture.
///
/// The `Default` value has white text of medium weight with a black outline,
/// at the bottom of the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    /// Whether subtitles keep the look that their file gives them.
    ///
    /// If it is `true`, ASS and SSA subtitles ignore most of the other fields.
    /// The default is `true`.
    pub file_styles: bool,
    /// Name of the font family, or an empty string for the system font.
    ///
    /// It also replaces a font that an ASS or SSA script names but that is not
    /// available.
    pub font: String,
    /// Weight of the font.
    pub weight: SubtitleWeight,
    /// Factor on the standard text size, which is 5% of the height of the
    /// picture.
    ///
    /// The range is [`SUBTITLE_SIZE_RANGE`], and the default is 1.0.
    pub size: f32,
    /// Color of the text.
    pub color: Rgb,
    /// What separates the text from the picture.
    pub edge: SubtitleEdge,
    /// Color of the outline or the shadow.
    pub edge_color: Rgb,
    /// Color of the box behind the text.
    pub background: Rgb,
    /// Opacity of the box behind the text, from 0 for no box to 1.
    ///
    /// The default is 0.
    pub background_opacity: f32,
    /// Area in which the text is placed.
    pub area: SubtitleArea,
    /// Distance of the text from the bottom of the area, as a fraction of its
    /// height.
    ///
    /// No subtitles go lower than this, except ASS and SSA subtitles that keep
    /// the look of their file. The range is [`SUBTITLE_POSITION_RANGE`], and
    /// the default is 0.04.
    pub position: f32,
}

/// Valid values of [`SubtitleStyle::size`].
pub const SUBTITLE_SIZE_RANGE: RangeInclusive<f32> = 0.5..=2.0;
/// Valid values of [`SubtitleStyle::position`].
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
    /// Returns a copy in which every number is in its valid range.
    ///
    /// A number that is not finite gets its default value.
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
