//! The color format that a user picks for a video.
//!
//! A video has a label that says how its colors are coded. Some files have no
//! label, or a wrong one. A [`ColorFormat`] then replaces it.

#[cfg(feature = "frames")]
use ffmpeg_next::{frame, util::color};
#[cfg(feature = "frames")]
use ffmpeg_safe::{Colors, is_rgb, remove_dolby_vision, remove_frame, sys};

/// How the colors of a video are coded, in place of what its label says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorFormat {
    /// SDR in BT.709. Use it for SDR video with an HDR label.
    Sdr,
    /// PQ in BT.2020, as in HDR10.
    Hdr10,
    /// PQ in P3 with the white point D65, as in the masters of many films.
    HdrP3,
    /// HLG in BT.2020, as in broadcasts.
    Hlg,
}

impl ColorFormat {
    /// All formats, in the order of a menu.
    pub const ALL: [Self; 4] = [Self::Sdr, Self::Hdr10, Self::HdrP3, Self::Hlg];

    /// Returns the name to show to a user.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sdr => "SDR",
            Self::Hdr10 => "HDR10",
            Self::HdrP3 => "HDR P3",
            Self::Hlg => "HLG",
        }
    }

    /// Returns the name for commands and for the file that saves the choice.
    pub fn key(self) -> &'static str {
        match self {
            Self::Sdr => "sdr",
            Self::Hdr10 => "hdr10",
            Self::HdrP3 => "hdr-p3",
            Self::Hlg => "hlg",
        }
    }

    /// Returns the format that [`key`](Self::key) names.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|each| each.key() == key)
    }

    /// Returns the format after `current`, or the one before it if `back` is
    /// `true`.
    ///
    /// The order is a cycle. `None`, which is what the label says, comes
    /// between the last and the first.
    pub fn step(current: Option<Self>, back: bool) -> Option<Self> {
        let count = Self::ALL.len() + 1;
        let at = Self::place(current);
        let at = (if back { at + count - 1 } else { at + 1 }) % count;
        at.checked_sub(1).map(|at| Self::ALL[at])
    }

    /// Returns the position of `current` in a list that starts with `None` and
    /// continues with [`ALL`](Self::ALL).
    pub fn place(current: Option<Self>) -> usize {
        current
            .and_then(|current| Self::ALL.iter().position(|each| *each == current))
            .map_or(0, |at| at + 1)
    }

    /// Returns the signal curve of the format, or `None` for SDR.
    pub fn transfer(self) -> Option<crate::Transfer> {
        match self {
            Self::Sdr => None,
            Self::Hdr10 | Self::HdrP3 => Some(crate::Transfer::Pq),
            Self::Hlg => Some(crate::Transfer::Hlg),
        }
    }

    /// Returns the color properties of a video in this format, whose label
    /// says `label` and whose pictures have `height` rows.
    ///
    /// The range stays. The matrix also stays if the label can be correct
    /// about it. Otherwise it is the usual one for the format. No standard
    /// names a matrix for [`HdrP3`](Self::HdrP3), so it is then the usual one
    /// for a picture of this height.
    #[cfg(feature = "frames")]
    pub fn colors(self, label: Colors, height: u32) -> Colors {
        use color::{Primaries, Space, TransferCharacteristic};
        let by_height = if height >= 720 {
            Space::BT709
        } else {
            Space::SMPTE170M
        };
        let was_hdr = matches!(
            label.transfer,
            TransferCharacteristic::SMPTE2084 | TransferCharacteristic::ARIB_STD_B67
        );
        // Dolby Vision's IPT is no matrix of a picture shown as it is.
        let named =
            Some(label.space).filter(|space| !matches!(space, Space::Unspecified | Space::IPT_C2));
        let wide = matches!(label.space, Space::BT2020NCL | Space::BT2020CL);
        let space = match self {
            Self::Sdr => named.filter(|_| !(was_hdr && wide)).unwrap_or(by_height),
            Self::HdrP3 => named.unwrap_or(by_height),
            Self::Hdr10 | Self::Hlg => named.filter(|_| was_hdr).unwrap_or(Space::BT2020NCL),
        };
        Colors {
            range: label.range,
            space,
            primaries: match self {
                Self::Sdr => Primaries::BT709,
                Self::HdrP3 => Primaries::SMPTE432,
                Self::Hdr10 | Self::Hlg => Primaries::BT2020,
            },
            transfer: match self {
                Self::Sdr => TransferCharacteristic::BT709,
                Self::Hdr10 | Self::HdrP3 => TransferCharacteristic::SMPTE2084,
                Self::Hlg => TransferCharacteristic::ARIB_STD_B67,
            },
        }
    }

    /// Replaces the label of `frame`, and removes the metadata that belongs to
    /// another format.
    ///
    /// Dolby Vision is always removed, because its metadata is only for the
    /// colors that the label names. The metadata of HDR10 and HDR10+ stays for
    /// PQ. The samples do not change.
    #[cfg(feature = "frames")]
    pub fn relabel(self, frame: &mut frame::Video) {
        let mut colors = self.colors(Colors::of_frame(frame), frame.height());
        if is_rgb(frame.format()) {
            colors.space = color::Space::RGB;
        }
        colors.label(frame);
        remove_dolby_vision(frame);
        if self.transfer() != Some(crate::Transfer::Pq) {
            remove_frame::<sys::MasteringDisplay>(frame);
            remove_frame::<sys::ContentLightLevel>(frame);
            remove_frame::<sys::DynamicHdrPlus>(frame);
        }
    }
}

#[cfg(all(test, feature = "frames"))]
#[path = "tests/format.rs"]
mod tests;
