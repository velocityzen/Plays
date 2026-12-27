//! The media that a receiver can play well.
//!
//! A receiver announces its capabilities in its TXT record:
//!
//! - `dec`: the video codecs that the hardware decodes
//! - `hdr`: the HDR formats that a screen shows
//! - `px`: the size of the largest screen
//! - `ch`: the number of audio channels
//!
//! An entry that is unknown is missing from the record. An entry that cannot
//! be read is ignored.

use std::collections::BTreeSet;

/// A video codec that hardware can decode.
///
/// Each kind of ProRes is separate, because some hardware decodes only some of
/// them. ProRes RAW is not in the list, because Plays does not decode it in
/// hardware.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Codec {
    /// H.264, also called AVC.
    H264,
    /// H.265, also called HEVC.
    Hevc,
    /// VP9.
    Vp9,
    /// AV1.
    Av1,
    /// ProRes 422 Proxy.
    ProResProxy,
    /// ProRes 422 LT.
    ProResLt,
    /// ProRes 422.
    ProRes422,
    /// ProRes 422 HQ.
    ProResHq,
    /// ProRes 4444.
    ProRes4444,
    /// ProRes 4444 XQ.
    ProRes4444Xq,
}

impl Codec {
    /// All codecs.
    pub const ALL: [Self; 10] = [
        Self::H264,
        Self::Hevc,
        Self::Vp9,
        Self::Av1,
        Self::ProResProxy,
        Self::ProResLt,
        Self::ProRes422,
        Self::ProResHq,
        Self::ProRes4444,
        Self::ProRes4444Xq,
    ];

    /// Returns the name of the codec in the TXT record.
    pub const fn key(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::Vp9 => "vp9",
            Self::Av1 => "av1",
            Self::ProResProxy => "prores-proxy",
            Self::ProResLt => "prores-lt",
            Self::ProRes422 => "prores-422",
            Self::ProResHq => "prores-hq",
            Self::ProRes4444 => "prores-4444",
            Self::ProRes4444Xq => "prores-xq",
        }
    }

    /// Returns the name of the codec, as text for the user.
    pub const fn name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Vp9 => "VP9",
            Self::Av1 => "AV1",
            Self::ProResProxy => "ProRes 422 Proxy",
            Self::ProResLt => "ProRes 422 LT",
            Self::ProRes422 => "ProRes 422",
            Self::ProResHq => "ProRes 422 HQ",
            Self::ProRes4444 => "ProRes 4444",
            Self::ProRes4444Xq => "ProRes 4444 XQ",
        }
    }

    /// Returns the kind of ProRes without the word "ProRes", or `None` for
    /// other codecs.
    pub const fn prores_kind(self) -> Option<&'static str> {
        match self {
            Self::ProResProxy => Some("Proxy"),
            Self::ProResLt => Some("LT"),
            Self::ProRes422 => Some("422"),
            Self::ProResHq => Some("HQ"),
            Self::ProRes4444 => Some("4444"),
            Self::ProRes4444Xq => Some("XQ"),
            Self::H264 | Self::Hevc | Self::Vp9 | Self::Av1 => None,
        }
    }

    fn keyed(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|codec| codec.key() == key)
    }
}

/// An HDR format that a screen can show.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Hdr {
    /// PQ, which HDR10, HDR10+ and Dolby Vision use.
    Pq,
    /// HLG, which is common in broadcasts.
    Hlg,
}

impl Hdr {
    /// All HDR formats.
    pub const ALL: [Self; 2] = [Self::Pq, Self::Hlg];

    /// Returns the name of the format in the TXT record.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pq => "pq",
            Self::Hlg => "hlg",
        }
    }

    /// Returns the name of the format, as text for the user.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pq => "PQ",
            Self::Hlg => "HLG",
        }
    }

    fn keyed(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|hdr| hdr.key() == key)
    }
}

/// The largest accepted width or height of a screen, in pixels.
pub const MAX_PIXELS: u32 = 65_536;
/// The largest accepted number of audio channels.
pub const MAX_CHANNELS: u16 = 64;

/// The media that a receiver can play well.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Capabilities {
    /// The video codecs that the hardware decodes.
    pub decodes: BTreeSet<Codec>,
    /// The HDR formats that a screen of the receiver shows.
    pub hdr: BTreeSet<Hdr>,
    /// The width and height of the largest screen, in pixels, if known.
    pub screen: Option<(u32, u32)>,
    /// The number of audio channels, if known.
    pub channels: Option<u16>,
}

impl Capabilities {
    /// Returns `true` if the hardware decodes `codec`.
    pub fn decodes(&self, codec: Codec) -> bool {
        self.decodes.contains(&codec)
    }

    /// Returns the entries for the TXT record.
    ///
    /// The entry `dec` is always there, and it is empty if the hardware
    /// decodes nothing. The other entries are there only if their value is
    /// known.
    pub fn txt(&self) -> Vec<(&'static str, String)> {
        let mut txt = vec![("dec", listed(self.decodes.iter().map(|c| c.key())))];
        if !self.hdr.is_empty() {
            txt.push(("hdr", listed(self.hdr.iter().map(|hdr| hdr.key()))));
        }
        if let Some((across, down)) = self.screen {
            txt.push(("px", format!("{across}x{down}")));
        }
        if let Some(channels) = self.channels {
            txt.push(("ch", channels.to_string()));
        }
        txt
    }

    /// Reads the capabilities from a TXT record. The function `get` returns
    /// the value of an entry.
    ///
    /// Unknown codecs and formats are ignored. A value that cannot be read
    /// counts as unknown.
    pub fn from_txt<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Self {
        let tokens = |key| {
            get(key)
                .unwrap_or_default()
                .split(',')
                .map(|token| token.trim().to_ascii_lowercase())
                .collect::<Vec<_>>()
        };
        Self {
            decodes: tokens("dec")
                .iter()
                .filter_map(|t| Codec::keyed(t))
                .collect(),
            hdr: tokens("hdr").iter().filter_map(|t| Hdr::keyed(t)).collect(),
            screen: get("px").and_then(screen),
            channels: get("ch")
                .and_then(|ch| ch.trim().parse().ok())
                .filter(|ch| (1..=MAX_CHANNELS).contains(ch)),
        }
    }
}

fn listed<'a>(keys: impl Iterator<Item = &'a str>) -> String {
    keys.collect::<Vec<_>>().join(",")
}

/// A screen as `3840x2160`, each side from 1 to `MAX_PIXELS`.
fn screen(px: &str) -> Option<(u32, u32)> {
    let (across, down) = px.trim().split_once(['x', 'X'])?;
    let side = |side: &str| {
        side.parse::<u32>()
            .ok()
            .filter(|side| (1..=MAX_PIXELS).contains(side))
    };
    Some((side(across)?, side(down)?))
}

#[cfg(test)]
#[path = "tests/capabilities_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/capabilities.rs"]
mod tests;
