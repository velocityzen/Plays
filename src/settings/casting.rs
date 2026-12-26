//! The settings on the Casting pane.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// A protocol Plays casts with, in the order of its name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Protocol {
    AirPlay,
    Chromecast,
    #[serde(rename = "DLNA")]
    Dlna,
    /// Other copies of Plays.
    Plays,
    Roon,
    /// For tests: `fake`'s devices.
    #[cfg(test)]
    Fake,
}

impl Protocol {
    /// What Settings and the commands call it.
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

    /// What it finds, as Settings say.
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

/// Which protocols look for devices to cast to, and how subtitles go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CastingSettings {
    /// Each protocol turned on or off, kept by its name ("Chromecast",
    /// "DLNA"). One left out is on.
    pub look_with: BTreeMap<Protocol, bool>,
    /// Text subtitles are always drawn into the video, looking just as they
    /// do in Plays, even where the video would otherwise go as it is: it's
    /// re-encoded to draw them. They're drawn in anyway where the video is
    /// re-encoded, and where the device can't show them as Plays does: ASS
    /// and SSA subtitles, and any sent to a DLNA TV.
    pub draw_text_subtitles: bool,
    /// Other Plays on the network can cast here: this one advertises itself
    /// and listens for them. Off, as listening has macOS ask whether Plays
    /// may use the network first.
    pub receive: bool,
    /// What other Plays show this one as; empty for this computer's name.
    pub receive_name: String,
}

impl CastingSettings {
    pub fn looks_with(&self, protocol: Protocol) -> bool {
        self.look_with.get(&protocol).copied().unwrap_or(true)
    }
}

#[cfg(test)]
#[path = "tests/casting.rs"]
mod tests;
