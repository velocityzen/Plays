//! The devices PlayCast acts as, which its device menu lists, and how
//! senders sign in to them. Each says of itself what the real device
//! says, so Plays sends it what it sends that device. All but the last
//! are AirPlay's (`AirPlayDevice`); the last is another Plays, which
//! senders pair with by a PIN alone.

use airplay::receiver::{Access, Kind};
use plist::{Dictionary, Value};
use serde::{Deserialize, Serialize};

/// A device PlayCast acts as, kept by name.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Device {
    /// HEVC and HDR, Dolby Vision 5 and 8, in fMP4.
    #[serde(rename = "apple-tv-4k")]
    AppleTv4k,
    /// HEVC up to 1080p, in fMP4.
    #[serde(rename = "apple-tv-hd")]
    AppleTvHd,
    /// AirPlay 1: H.264 in MPEG-TS, told what to play with `/play`.
    #[serde(rename = "apple-tv-3")]
    AppleTv3,
    /// A TV with AirPlay 2 built in, as LG's: it stretches every picture to
    /// its screen, so Plays fills the picture to the screen's shape.
    #[serde(rename = "airplay-tv")]
    AirPlayTv,
    /// Another Plays, sent the file or stream as it is.
    #[serde(rename = "plays")]
    Plays,
}

impl Device {
    /// The AirPlay ones, in the menu's order.
    #[cfg(test)]
    pub const AIRPLAY: [Self; 4] = [
        Self::AppleTv4k,
        Self::AppleTvHd,
        Self::AppleTv3,
        Self::AirPlayTv,
    ];

    /// Every one, in the menu's order.
    pub const ALL: [Self; 5] = [
        Self::AppleTv4k,
        Self::AppleTvHd,
        Self::AppleTv3,
        Self::AirPlayTv,
        Self::Plays,
    ];

    /// What the menu calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::AppleTv4k => "Apple TV 4K",
            Self::AppleTvHd => "Apple TV HD",
            Self::AppleTv3 => "Apple TV 3",
            Self::AirPlayTv => "LG TV, AirPlay 2 built in",
            Self::Plays => "Plays",
        }
    }

    /// The model it says it is; for a Plays, the service it's found as.
    pub fn model(self) -> &'static str {
        match self {
            Self::AppleTv4k => "AppleTV11,1",
            Self::AppleTvHd => "AppleTV5,3",
            Self::AppleTv3 => "AppleTV3,1",
            Self::AirPlayTv => "OLED65C3PUA",
            Self::Plays => "_plays._tcp",
        }
    }

    /// The AirPlay device it is; none for a Plays.
    pub fn airplay(self) -> Option<AirPlayDevice> {
        (self != Self::Plays).then_some(AirPlayDevice(self))
    }
}

/// A device PlayCast acts as over AirPlay: any but a Plays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AirPlayDevice(Device);

impl AirPlayDevice {
    pub fn model(self) -> &'static str {
        self.0.model()
    }

    /// The AirPlay features it says it has, low word first: video and
    /// AirPlay 2 for an Apple TV; AirPlay 2's video alone for a TV with it
    /// built in; AirPlay 1's video for an Apple TV 3.
    pub fn features(self) -> &'static str {
        match self.0 {
            Device::AppleTv3 => "0x5A7FFFF7,0xE",
            Device::AirPlayTv => "0x7F8AD0,0x38BCF46",
            _ => "0x4A7FDFD5,0x3C177FDE",
        }
    }

    /// The receiver it is, letting senders in by `sign_in`.
    pub fn receiver(self, sign_in: SignIn) -> Kind {
        let access = match sign_in {
            SignIn::Pin => Access::Pin,
            SignIn::Password => Access::Password,
            SignIn::Open => Access::Open,
        };
        match self.0 {
            Device::AppleTv3 => Kind::OldTv(access),
            _ => Kind::Tv(access),
        }
    }

    /// What it answers `GET /info` with: a TV with AirPlay built in says
    /// what its screen shows, 4K with HDR10, HLG and Dolby Vision; an Apple
    /// TV says nothing.
    pub fn info(self) -> Option<Dictionary> {
        if self.0 != Device::AirPlayTv {
            return None;
        }
        let number = |n: u64| Value::Integer(n.into());
        let mode = |name: &str| {
            let mut mode = Dictionary::new();
            mode.insert("HDRMode".into(), name.into());
            mode.insert("highestPlayableWidth".into(), number(3840));
            mode.insert("highestPlayableHeight".into(), number(2160));
            mode.insert("highestPlayableFrameRate".into(), number(60));
            Value::Dictionary(mode)
        };
        let mut display = Dictionary::new();
        display.insert("widthPixels".into(), number(3840));
        display.insert("heightPixels".into(), number(2160));
        display.insert("maxFPS".into(), number(60));
        let modes = ["SDR", "HDR10", "HLG", "DoVi"].map(mode);
        display.insert("HDRSupportedModes".into(), Value::Array(modes.into()));
        let mut info = Dictionary::new();
        info.insert("model".into(), self.model().into());
        info.insert(
            "displays".into(),
            Value::Array(vec![Value::Dictionary(display)]),
        );
        Some(info)
    }
}

/// How a sender signs in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignIn {
    /// With a PIN it shows, new each time a sender pairs.
    Pin,
    /// With its password.
    Password,
    /// With nothing.
    Open,
}

impl SignIn {
    /// Every one, in the menu's order.
    pub const ALL: [Self; 3] = [Self::Pin, Self::Password, Self::Open];

    /// What the menu calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pin => "PIN",
            Self::Password => "Password",
            Self::Open => "Open",
        }
    }
}

#[cfg(test)]
#[path = "tests/device.rs"]
mod tests;
