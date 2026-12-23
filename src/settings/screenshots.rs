//! The settings on the Screenshots pane.

use std::ops::RangeInclusive;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotFormat {
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// How screenshots of HDR video are saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotHdr {
    /// Tone mapped, as an SDR screen shows it.
    Sdr,
    /// As it is, in a 16-bit PNG tagged BT.2020 PQ or HLG.
    Keep,
}

/// Where screenshots go and what they are like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotSettings {
    /// `None` for the Pictures folder.
    #[serde(with = "folder_address")]
    pub folder: Option<PathBuf>,
    pub format: ScreenshotFormat,
    /// JPEG quality, from 1 to 100.
    pub jpeg_quality: u8,
    /// With the subtitles showing drawn in.
    pub subtitles: bool,
    pub hdr: ScreenshotHdr,
}

/// The folder in the settings' file, as `media::source::as_address` has a
/// path.
mod folder_address {
    use std::path::PathBuf;

    use media::source::{address, addressed};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[allow(clippy::ref_option)] // As serde has it.
    pub fn serialize<S: Serializer>(folder: &Option<PathBuf>, to: S) -> Result<S::Ok, S::Error> {
        folder.as_deref().map(address).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<PathBuf>, D::Error> {
        let text = Option::<String>::deserialize(from)?;
        Ok(text.as_deref().map(addressed))
    }
}

pub const JPEG_QUALITY_RANGE: RangeInclusive<u8> = 50..=100;

impl Default for ScreenshotSettings {
    fn default() -> Self {
        Self {
            folder: None,
            format: ScreenshotFormat::Png,
            jpeg_quality: 90,
            subtitles: true,
            hdr: ScreenshotHdr::Sdr,
        }
    }
}

impl ScreenshotSettings {
    /// The folder screenshots go to: the one picked, else Pictures (or
    /// home, on a system without one).
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder
            .clone()
            .or_else(dirs::picture_dir)
            .or_else(dirs::home_dir)
    }

    /// The format a screenshot is saved in: PNG for video with `alpha`,
    /// which keeps it, else the one picked.
    pub fn format_for(&self, alpha: bool) -> ScreenshotFormat {
        if alpha {
            ScreenshotFormat::Png
        } else {
            self.format
        }
    }

    /// Whether HDR video is saved as HDR, which only PNG can be.
    pub fn keeps_hdr(&self) -> bool {
        self.hdr == ScreenshotHdr::Keep && self.format == ScreenshotFormat::Png
    }

    pub fn jpeg_quality(&self) -> u8 {
        self.jpeg_quality
            .clamp(*JPEG_QUALITY_RANGE.start(), *JPEG_QUALITY_RANGE.end())
    }
}

#[cfg(test)]
#[path = "tests/screenshots.rs"]
mod tests;
