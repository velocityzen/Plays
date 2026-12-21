//! The settings on the Casting pane.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cast::Protocol;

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
