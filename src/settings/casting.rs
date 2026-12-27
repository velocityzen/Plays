//! The settings on the Casting pane.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// A protocol for casting. The variants are in the order of their names.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Protocol {
    AirPlay,
    Chromecast,
    #[serde(rename = "DLNA")]
    Dlna,
    /// The protocol between two copies of Plays.
    Plays,
    Roon,
    /// A protocol for tests, with the devices of the module `fake`.
    #[cfg(test)]
    Fake,
}

impl Protocol {
    /// Returns the name of the protocol in Settings and in the commands.
    pub const fn name(self) -> &'static str {
        match self {
            Self::AirPlay => "AirPlay",
            Self::Chromecast => "Chromecast",
            Self::Dlna => "DLNA",
            Self::Plays => "Plays",
            Self::Roon => "Roon",
            #[cfg(test)]
            Self::Fake => "Fake",
        }
    }

    /// Returns a description of the devices that the protocol finds, for
    /// Settings.
    pub const fn finds(self) -> &'static str {
        match self {
            Self::AirPlay => "Apple TVs and TVs with AirPlay",
            Self::Chromecast => "Chromecasts, Google TVs and Nest speakers",
            Self::Dlna => "TVs and speakers that play from the network",
            Self::Plays => "Plays on other computers",
            Self::Roon => "Outputs of a Roon Server, for music",
            #[cfg(test)]
            Self::Fake => "fake devices",
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The protocols that look for devices, the subtitles of a cast, and the
/// settings for receiving.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CastingSettings {
    /// Whether each protocol looks for devices. A protocol that is not in the
    /// map does.
    pub look_with: BTreeMap<Protocol, bool>,
    /// Whether text subtitles are always drawn into the video, so that they
    /// look the same as in Plays.
    ///
    /// This needs a new encoding of the video, also when the device could play
    /// the original. Even if this is `false`, Plays draws the subtitles in
    /// these cases:
    ///
    /// - The video needs a new encoding for another reason.
    /// - The subtitles have the format ASS or SSA.
    /// - The device is a DLNA TV.
    pub draw_text_subtitles: bool,
    /// Whether other copies of Plays can cast to this one.
    ///
    /// The default is `false`, because macOS asks the user for permission when
    /// an app starts to listen on the network.
    pub receive: bool,
    /// The name that other copies of Plays show for this one. If it is empty,
    /// they show the name of the computer.
    pub receive_name: String,
}

impl CastingSettings {
    /// Returns `true` if `protocol` looks for devices.
    pub fn looks_with(&self, protocol: Protocol) -> bool {
        self.look_with.get(&protocol).copied().unwrap_or(true)
    }
}

#[cfg(test)]
#[path = "tests/casting.rs"]
mod tests;
