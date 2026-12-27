//! The devices that PlayCast can emulate, and the ways to sign in to them.
//!
//! Each device describes itself with the same data as the real device. Plays
//! therefore sends it the same media as the real device gets.
//!
//! The AirPlay devices ([`AirPlayDevice`]) have the sign-in methods of
//! [`SignIn`]. The DLNA devices ([`DlnaDevice`]) and the Google Cast devices
//! accept every sender. The last device is another Plays, which senders always
//! pair with by a PIN.

use airplay::receiver::{Access, Kind as Receiving};
use plist::{Dictionary, Value};
use serde::{Deserialize, Serialize};

/// A device that PlayCast can emulate. The settings file stores it by name.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Device {
    /// An Apple TV 4K. It gets HEVC and HDR, with Dolby Vision profiles 5 and
    /// 8, in fragmented MP4.
    #[serde(rename = "apple-tv-4k")]
    AppleTv4k,
    /// An Apple TV HD. It gets HEVC up to 1080p in fragmented MP4.
    #[serde(rename = "apple-tv-hd")]
    AppleTvHd,
    /// An Apple TV 3, which uses AirPlay 1. It gets H.264 in MPEG-TS, and the
    /// `/play` request tells it what to play.
    #[serde(rename = "apple-tv-3")]
    AppleTv3,
    /// A TV with built-in AirPlay 2, such as an LG TV.
    ///
    /// Such a TV stretches every picture to its screen. Plays therefore adds
    /// bars to the picture, so that it has the shape of the screen.
    #[serde(rename = "airplay-tv")]
    AirPlayTv,
    /// A DLNA TV that lists the file types and the codecs that it plays.
    #[serde(rename = "dlna-tv")]
    DlnaTv,
    /// A DLNA set-top box that claims to play everything.
    ///
    /// Many real boxes claim this without being able to. Plays therefore sends
    /// H.264 and AAC in MPEG-TS, which all of them play.
    #[serde(rename = "dlna-box")]
    DlnaBox,
    /// A Google TV Streamer. It gets H.264, HEVC, VP9 and AV1 up to 4K, with
    /// HDR, in fragmented MP4.
    #[serde(rename = "google-tv-streamer")]
    GoogleTvStreamer,
    /// A Chromecast with Google TV (HD). It gets H.264, HEVC and VP9 up to
    /// 1080p, with HDR, in fragmented MP4.
    #[serde(rename = "chromecast-hd")]
    ChromecastHd,
    /// A Chromecast of the first three generations. It gets H.264 and VP8 up
    /// to 1080p, in MPEG-TS.
    #[serde(rename = "chromecast")]
    Chromecast,
    /// Another Plays. It gets the original file or stream.
    #[serde(rename = "plays")]
    Plays,
}

impl Device {
    /// The AirPlay devices, in the order of the menu.
    #[cfg(test)]
    pub const AIRPLAY: [Self; 4] = [
        Self::AppleTv4k,
        Self::AppleTvHd,
        Self::AppleTv3,
        Self::AirPlayTv,
    ];

    /// All devices, in the order of the menu.
    pub const ALL: [Self; 10] = [
        Self::AppleTv4k,
        Self::AppleTvHd,
        Self::AppleTv3,
        Self::AirPlayTv,
        Self::DlnaTv,
        Self::DlnaBox,
        Self::GoogleTvStreamer,
        Self::ChromecastHd,
        Self::Chromecast,
        Self::Plays,
    ];

    /// Returns the name of the device in the menu.
    pub fn name(self) -> &'static str {
        match self {
            Self::AppleTv4k => "Apple TV 4K",
            Self::AppleTvHd => "Apple TV HD",
            Self::AppleTv3 => "Apple TV 3",
            Self::AirPlayTv => "LG TV, AirPlay 2 built in",
            Self::DlnaTv => "TV, DLNA",
            Self::DlnaBox => "Set-top box, DLNA",
            Self::GoogleTvStreamer => "Google TV Streamer",
            Self::ChromecastHd => "Chromecast HD",
            Self::Chromecast => "Chromecast",
            Self::Plays => "Plays",
        }
    }

    /// Returns the model name that the device reports to senders.
    ///
    /// For [`Device::Plays`], this is the mDNS service type that senders
    /// search for.
    pub fn model(self) -> &'static str {
        match self {
            Self::AppleTv4k => "AppleTV11,1",
            Self::AppleTvHd => "AppleTV5,3",
            Self::AppleTv3 => "AppleTV3,1",
            Self::AirPlayTv => "OLED65C3PUA",
            Self::DlnaTv => "PlayCast TV",
            Self::DlnaBox => "PlayCast Box",
            Self::GoogleTvStreamer => "Google TV Streamer",
            Self::ChromecastHd => "Chromecast HD",
            Self::Chromecast => "Chromecast",
            Self::Plays => "_plays._tcp",
        }
    }

    /// Returns the protocol of the device, with its details for that protocol.
    pub fn kind(self) -> Kind {
        match self {
            Self::AppleTv4k | Self::AppleTvHd | Self::AppleTv3 | Self::AirPlayTv => {
                Kind::AirPlay(AirPlayDevice(self))
            }
            Self::DlnaTv => Kind::Dlna(DlnaDevice::Tv),
            Self::DlnaBox => Kind::Dlna(DlnaDevice::Box),
            Self::GoogleTvStreamer | Self::ChromecastHd | Self::Chromecast => Kind::Chromecast,
            Self::Plays => Kind::Plays,
        }
    }

    /// Returns the AirPlay device, or `None` if the device uses another
    /// protocol.
    pub fn airplay(self) -> Option<AirPlayDevice> {
        match self.kind() {
            Kind::AirPlay(device) => Some(device),
            Kind::Dlna(_) | Kind::Chromecast | Kind::Plays => None,
        }
    }
}

/// A device, sorted by the protocol that senders use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An AirPlay device.
    AirPlay(AirPlayDevice),
    /// A DLNA renderer, which is a device that plays media.
    Dlna(DlnaDevice),
    /// A Google Cast device. Senders derive the formats that it plays from its
    /// model name.
    Chromecast,
    /// Another Plays.
    Plays,
}

/// A DLNA device that PlayCast can emulate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DlnaDevice {
    /// A TV that lists what it plays.
    Tv,
    /// A set-top box that claims to play everything.
    Box,
}

/// What a TV says it plays: MP4 and MPEG-TS, its codecs in the names of
/// DLNA's profiles, a 4K one's among them; and Matroska, which has none.
const TV_PLAYS: [&str; 9] = [
    "http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AAC",
    "http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AC3",
    "http-get:*:video/mp4:DLNA.ORG_PN=HEVC_MP4_MP_UHD_AAC",
    "http-get:*:video/mp4:DLNA.ORG_PN=HEVC_MP4_MP_UHD_AC3",
    "http-get:*:video/mpeg:DLNA.ORG_PN=AVC_TS_HP_HD_AAC",
    "http-get:*:video/mpeg:DLNA.ORG_PN=AVC_TS_HP_HD_AC3",
    "http-get:*:video/mpeg:DLNA.ORG_PN=HEVC_TS_MP_UHD_AAC",
    "http-get:*:video/mpeg:DLNA.ORG_PN=HEVC_TS_MP_UHD_AC3",
    "http-get:*:video/x-matroska:*",
];

impl DlnaDevice {
    /// Returns the formats that the device claims to play, as a
    /// comma-separated list of DLNA protocol info entries.
    pub fn plays(self) -> String {
        match self {
            Self::Tv => TV_PLAYS.join(","),
            Self::Box => "http-get:*:*:*".into(),
        }
    }
}

/// An AirPlay device that PlayCast can emulate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AirPlayDevice(Device);

impl AirPlayDevice {
    /// Returns the model name that the device reports to senders.
    pub fn model(self) -> &'static str {
        self.0.model()
    }

    /// Returns the AirPlay feature flags of the device, as two hexadecimal
    /// words with the low word first.
    ///
    /// An Apple TV has video and AirPlay 2. A TV with built-in AirPlay 2 has
    /// only the video of AirPlay 2. An Apple TV 3 has the video of AirPlay 1.
    pub fn features(self) -> &'static str {
        match self.0 {
            Device::AppleTv3 => "0x5A7FFFF7,0xE",
            Device::AirPlayTv => "0x7F8AD0,0x38BCF46",
            _ => "0x4A7FDFD5,0x3C177FDE",
        }
    }

    /// Returns the kind of receiver that acts as this device, with the sign-in
    /// method `sign_in`.
    pub fn receiver(self, sign_in: SignIn) -> Receiving {
        let access = match sign_in {
            SignIn::Pin => Access::Pin,
            SignIn::Password => Access::Password,
            SignIn::Open => Access::Open,
        };
        match self.0 {
            Device::AppleTv3 => Receiving::OldTv(access),
            _ => Receiving::Tv(access),
        }
    }

    /// Returns the response to `GET /info`, or `None` if the device sends no
    /// information.
    ///
    /// A TV with built-in AirPlay describes its screen: 4K at 60 frames per
    /// second, with HDR10, HLG and Dolby Vision. An Apple TV sends nothing.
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

/// The way a sender signs in to an AirPlay device.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignIn {
    /// With a PIN that the device shows. The PIN is new for each pairing.
    Pin,
    /// With the password in the settings.
    Password,
    /// Without a PIN or a password.
    Open,
}

impl SignIn {
    /// All ways to sign in, in the order of the menu.
    pub const ALL: [Self; 3] = [Self::Pin, Self::Password, Self::Open];

    /// Returns the name of the sign-in method in the menu.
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
