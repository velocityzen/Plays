//! The settings on the Screenshots pane.

use std::ops::RangeInclusive;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The file format of a screenshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotFormat {
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    /// Returns the file extension, without a dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// How to save a screenshot of HDR video.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotHdr {
    /// Converted to SDR with tone mapping.
    Sdr,
    /// In HDR, as a PNG file with 16 bits and a BT.2020 PQ or HLG tag.
    Keep,
}

/// The folder and the format of screenshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotSettings {
    /// The folder, or `None` for the Pictures folder.
    #[serde(with = "folder_address")]
    pub folder: Option<PathBuf>,
    pub format: ScreenshotFormat,
    /// The JPEG quality. [`JPEG_QUALITY_RANGE`] contains the values that the
    /// app uses.
    pub jpeg_quality: u8,
    /// Whether a screenshot contains the subtitles.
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

/// The range of the JPEG quality.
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
    /// Returns the folder for screenshots. If the user selected none, this is
    /// the Pictures folder, or the home folder on a system without one.
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder
            .clone()
            .or_else(dirs::picture_dir)
            .or_else(dirs::home_dir)
    }

    /// Returns the file format for a screenshot. Video with transparency
    /// (`alpha`) always uses PNG, because JPEG cannot store it.
    pub fn format_for(&self, alpha: bool) -> ScreenshotFormat {
        if alpha {
            ScreenshotFormat::Png
        } else {
            self.format
        }
    }

    /// Returns `true` if a screenshot of HDR video stays in HDR. This needs
    /// the PNG format.
    pub fn keeps_hdr(&self) -> bool {
        self.hdr == ScreenshotHdr::Keep && self.format == ScreenshotFormat::Png
    }

    /// Returns the JPEG quality, limited to [`JPEG_QUALITY_RANGE`].
    pub fn jpeg_quality(&self) -> u8 {
        self.jpeg_quality
            .clamp(*JPEG_QUALITY_RANGE.start(), *JPEG_QUALITY_RANGE.end())
    }
}

#[cfg(test)]
#[path = "tests/screenshots.rs"]
mod tests;
