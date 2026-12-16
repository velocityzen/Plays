//! What a receiving Plays tells others it can do, in its advert's TXT
//! record: the video codecs its hardware decodes (`dec`), the HDR its
//! screens show (`hdr`), its largest screen (`px`), and its sound
//! output's channels (`ch`). What isn't known is left out, and so is
//! what can't be read.

use std::collections::BTreeSet;

/// A video codec a Plays's hardware may decode: ProRes by each of its
/// kinds, as its files name them, since a GPU may decode some and not
/// others. ProRes RAW, which no Plays decodes on its GPU, isn't one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Codec {
    H264,
    Hevc,
    Vp9,
    Av1,
    ProResProxy,
    ProResLt,
    ProRes422,
    ProResHq,
    ProRes4444,
    ProRes4444Xq,
}

impl Codec {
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

    /// As the TXT record names it.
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

    /// As it's shown.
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

    /// Its kind of ProRes, as it's shown after "ProRes", if it's one.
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

/// HDR a Plays's screen shows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Hdr {
    /// HDR10's, and Dolby Vision's and HDR10+'s beneath their own curves.
    Pq,
    Hlg,
}

impl Hdr {
    pub const ALL: [Self; 2] = [Self::Pq, Self::Hlg];

    /// As the TXT record names it.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pq => "pq",
            Self::Hlg => "hlg",
        }
    }

    /// As it's shown.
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

/// The most pixels a side of a screen has, as a TXT record says it.
pub const MOST_PIXELS: u32 = 65_536;
/// The most channels a sound output has, as a TXT record says it.
pub const MOST_CHANNELS: u16 = 64;

/// What a Plays tells others it can do.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Capabilities {
    /// The video codecs its hardware decodes.
    pub decodes: BTreeSet<Codec>,
    /// The HDR a screen of its shows.
    pub hdr: BTreeSet<Hdr>,
    /// Its largest screen, in pixels across and down.
    pub screen: Option<(u32, u32)>,
    /// Its sound output's channels.
    pub channels: Option<u16>,
}

impl Capabilities {
    pub fn decodes(&self, codec: Codec) -> bool {
        self.decodes.contains(&codec)
    }

    /// As TXT entries: `dec` always, empty for none, and the others where
    /// they're known.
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

    /// Read from a TXT record, `get` giving each entry by its key. A codec
    /// or HDR not known here is left out, and a screen or channels that
    /// can't be read aren't known.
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
                .filter(|ch| (1..=MOST_CHANNELS).contains(ch)),
        }
    }
}

fn listed<'a>(keys: impl Iterator<Item = &'a str>) -> String {
    keys.collect::<Vec<_>>().join(",")
}

/// A screen as `3840x2160`, each side from 1 to `MOST_PIXELS`.
fn screen(px: &str) -> Option<(u32, u32)> {
    let (across, down) = px.trim().split_once(['x', 'X'])?;
    let side = |side: &str| {
        side.parse::<u32>()
            .ok()
            .filter(|side| (1..=MOST_PIXELS).contains(side))
    };
    Some((side(across)?, side(down)?))
}

#[cfg(test)]
#[path = "tests/capabilities_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/capabilities.rs"]
mod tests;
