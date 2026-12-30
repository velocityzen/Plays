//! A receiver, as its mDNS records describe it.
//!
//! The record `_airplay._tcp` says what the receiver is and what it can do.
//! The record `_raop._tcp` says how it accepts sound.

use std::net::{IpAddr, SocketAddr};

pub use network::mdns::Record;

use network::Identified;
use pairing::hex::unhex;

/// The features that a receiver announces, as a set of bits. The constants are
/// bit numbers for [`has`](Self::has).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Features(pub u64);

impl Features {
    /// Plays video.
    pub const VIDEO: u32 = 0;
    /// Plays sound.
    pub const AUDIO: u32 = 9;
    /// Accepts each packet of sound more than once.
    pub const AUDIO_REDUNDANT: u32 = 11;
    /// Supports the unified media control of AirPlay 2.
    pub const UNIFIED_MEDIA_CONTROL: u32 = 38;
    /// Accepts buffered sound.
    pub const BUFFERED_AUDIO: u32 = 40;
    /// Has a PTP clock.
    pub const PTP: u32 = 41;
    /// Supports HomeKit pairing.
    pub const HOMEKIT_PAIRING: u32 = 46;
    /// Supports system pairing and transient pairing.
    pub const COREUTILS_PAIRING: u32 = 48;
    /// Plays video with the second version of the video protocol.
    pub const VIDEO_V2: u32 = 49;
    /// Accepts information about the current media as one property list, with
    /// `POST /command`.
    pub const NOW_PLAYING_PLIST: u32 = 50;
    /// Supports the request SETPEERSX, which describes each PTP peer with a
    /// dictionary.
    pub const PEERS_EXTENDED: u32 = 52;
    /// Accepts copies of earlier frames in a packet, in the format of RFC
    /// 2198.
    pub const RFC2198_REDUNDANT: u32 = 61;

    /// Reads the text from an mDNS record, which is `0xLOW` or `0xLOW,0xHIGH`.
    /// Each part has 32 bits.
    ///
    /// Returns `None` if the text is not valid.
    pub fn parse(text: &str) -> Option<Self> {
        let word = |part: &str| {
            let digits = part
                .trim()
                .strip_prefix("0x")
                .or(part.trim().strip_prefix("0X"))?;
            u32::from_str_radix(digits, 16).ok()
        };
        let mut parts = text.split(',');
        let low = word(parts.next()?)?;
        let high = match parts.next() {
            Some(part) => word(part)?,
            None => 0,
        };
        parts
            .next()
            .is_none()
            .then_some(Self(u64::from(high) << 32 | u64::from(low)))
    }

    /// Returns `true` if the receiver has the feature with the number `bit`.
    pub fn has(self, bit: u32) -> bool {
        self.0 & (1 << bit) != 0
    }
}

/// Status flags (`flags`, `sf`) that say what pairing it wants.
const PIN_REQUIRED: u32 = 0x8;
const PASSWORD_REQUIRED: u32 = 0x80;
const ONE_TIME_PAIRING: u32 = 0x200;

/// How a receiver lets a sender in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pairing {
    /// No pairing. The receiver accepts everyone.
    None,
    /// Transient pairing, which needs no credentials.
    Transient,
    /// Pairing with a PIN that the receiver shows. This is necessary once. Use
    /// [`PinPairing`](crate::PinPairing).
    Pin,
    /// A password that the owner of the receiver chose. Use
    /// [`PasswordPairing`](crate::PasswordPairing).
    Password,
}

/// The information about the current media that a speaker can show.
///
/// If `media_remote` is `true`, the speaker accepts all of it in one message.
/// If not, it accepts only the kinds that are `true` here. Some speakers end
/// the stream if they get another kind.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Shows {
    /// Whether it shows the title, the artist and the album.
    pub listing: bool,
    /// Whether it shows the cover.
    pub artwork: bool,
    /// Whether it shows the progress.
    pub progress: bool,
    /// Whether it accepts all information in one message, in the format of the
    /// MediaRemote framework from Apple.
    pub media_remote: bool,
}

/// How to repeat realtime sound, so that a lost packet causes no gap.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Redundancy {
    /// Send a packet again only when the receiver asks for it.
    #[default]
    None,
    /// Send each packet a second time, before the next packet.
    Repeated,
    /// Add the frames of earlier packets to each packet, in the format of RFC
    /// 2198.
    Carried,
}

/// The parts of the volume control that a speaker leaves to the sender. The
/// sender then scales the samples before it sends them.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Leaves {
    /// Whether the sender controls the volume (`sv`). This includes muting.
    pub volume: bool,
    /// Whether the sender controls only muting (`sm`).
    pub mute: bool,
}

impl Leaves {
    /// The level the sender plays at for a speaker set to `volume`, 0 to 1;
    /// none for a speaker that does it all itself.
    pub(crate) fn level(self, volume: f32) -> Option<f32> {
        if self.volume {
            Some(volume.clamp(0.0, 1.0))
        } else {
            self.mute.then_some(if volume > 0.0 { 1.0 } else { 0.0 })
        }
    }
}

/// A receiver on the network.
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    /// The id, which is a MAC address in hex without colons. It does not
    /// change when the name or the address changes.
    pub id: String,
    /// The name of the receiver, as text for the user.
    pub name: String,
    /// The model, such as `AppleTV14,1`.
    pub model: String,
    /// The manufacturer, if the receiver announces it.
    pub manufacturer: Option<String>,
    /// The addresses of the receiver, in the order to try them. A receiver on
    /// several networks has one or more on each, and this computer cannot
    /// always reach all of them.
    pub addresses: Vec<SocketAddr>,
    /// The features that the receiver announces.
    pub features: Features,
    flags: u32,
    /// The codecs that the receiver accepts (`cn`): 0 is PCM, 1 is ALAC, 2 is
    /// AAC-LC, and 3 is AAC-ELD.
    pub codecs: Vec<u8>,
    /// The kinds of encryption that the receiver accepts for sound (`et`): 0
    /// is none, and 1 is RSA. There are other values.
    pub encryptions: Vec<u8>,
    /// The information that the receiver shows (`md`): 0 is the title, artist
    /// and album, 1 is the cover, and 2 is the progress.
    pub metadata: Vec<u8>,
    /// The parts of the volume control that the receiver leaves to the sender
    /// (`sv` and `sm`).
    pub leaves: Leaves,
    /// The public key that the receiver announces (`pk`).
    ///
    /// Do not trust this value, because any device on the network can announce
    /// it. This crate does not use it. The [`Credentials`](crate::Credentials)
    /// contain the key that the receiver proved during pairing.
    pub public_key: Option<[u8; 32]>,
}

impl Identified for Device {
    fn id(&self) -> &str {
        &self.id
    }
}

/// A MAC address in the form `_raop._tcp` names use: hex, no colons.
pub(crate) fn normalize_id(id: &str) -> String {
    id.chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_uppercase()
}

fn numbers(list: Option<&str>) -> Vec<u8> {
    list.into_iter()
        .flat_map(|list| list.split(','))
        .filter_map(|n| n.trim().parse().ok())
        .collect()
}

fn is_true(text: Option<&str>) -> bool {
    text.is_some_and(|text| text.trim().eq_ignore_ascii_case("true"))
}

fn public_key(hex: Option<&str>) -> Option<[u8; 32]> {
    unhex(hex?)?.try_into().ok()
}

fn flags(text: Option<&str>) -> u32 {
    text.and_then(|text| {
        let digits = text.strip_prefix("0x").unwrap_or(text);
        u32::from_str_radix(digits, 16).ok()
    })
    .unwrap_or(0)
}

impl Device {
    /// Creates a device from its mDNS records. One of the two records is
    /// enough.
    ///
    /// Returns `None` if the records do not describe a receiver.
    pub fn from_records(airplay: Option<&Record>, raop: Option<&Record>) -> Option<Self> {
        let main = airplay.or(raop)?;
        let get = |airplay_key: &str, raop_key: &str| {
            airplay
                .and_then(|record| record.txt(airplay_key))
                .or_else(|| raop.and_then(|record| record.txt(raop_key)))
        };
        let raop_name = raop.and_then(|record| record.instance.split_once('@'));
        let id = airplay
            .and_then(|record| record.txt("deviceid"))
            .map(normalize_id)
            .or_else(|| raop_name.map(|(mac, _)| normalize_id(mac)))?;
        let name = network::shown_name(match airplay {
            Some(record) => &record.instance,
            None => raop_name.map_or(&main.instance, |(_, name)| name),
        });
        let features = match get("features", "ft") {
            Some(text) => Features::parse(text)?,
            // Older AirPlay 1 speakers, the first AirPort Express among
            // them, don't say: what they do is take sound.
            None if airplay.is_none() => Features(1 << Features::AUDIO),
            None => return None,
        };
        Some(Self {
            id,
            name,
            model: get("model", "am").unwrap_or_default().to_owned(),
            manufacturer: get("manufacturer", "manufacturer").map(str::to_owned),
            addresses: Some(main.socket_addresses()).filter(|addresses| !addresses.is_empty())?,
            features,
            flags: flags(get("flags", "sf")),
            codecs: numbers(raop.and_then(|record| record.txt("cn"))),
            encryptions: numbers(raop.and_then(|record| record.txt("et"))),
            metadata: numbers(raop.and_then(|record| record.txt("md"))),
            leaves: Leaves {
                volume: is_true(raop.and_then(|record| record.txt("sv"))),
                mute: is_true(raop.and_then(|record| record.txt("sm"))),
            },
            public_key: public_key(get("pk", "pk")),
        })
    }

    /// Returns `true` if the receiver has one of the addresses in `ips`.
    pub fn is_at(&self, ips: &[IpAddr]) -> bool {
        self.addresses
            .iter()
            .any(|address| ips.contains(&address.ip()))
    }

    /// Returns `true` if the receiver shows video, as a TV or a set-top box
    /// does.
    pub fn shows_video(&self) -> bool {
        self.features.has(Features::VIDEO) || self.features.has(Features::VIDEO_V2)
    }

    /// Returns `true` if the receiver plays sound.
    pub fn plays_audio(&self) -> bool {
        self.features.has(Features::AUDIO)
    }

    /// Returns `true` if the receiver accepts buffered sound. This needs
    /// AirPlay 2 and a PTP clock.
    pub fn takes_buffered(&self) -> bool {
        self.airplay2()
            && self.features.has(Features::BUFFERED_AUDIO)
            && self.features.has(Features::PTP)
    }

    /// Returns `true` if the receiver supports AirPlay 2.
    pub fn airplay2(&self) -> bool {
        self.features.has(Features::UNIFIED_MEDIA_CONTROL)
            || self.features.has(Features::COREUTILS_PAIRING)
    }

    /// Returns the information about the current media that the receiver can
    /// show.
    pub fn shows(&self) -> Shows {
        Shows {
            listing: self.metadata.contains(&0),
            artwork: self.metadata.contains(&1),
            progress: self.metadata.contains(&2),
            media_remote: self.airplay2() && self.features.has(Features::NOW_PLAYING_PLIST),
        }
    }

    /// Returns how to repeat realtime sound for this receiver.
    pub fn redundancy(&self) -> Redundancy {
        if self.airplay2() && self.features.has(Features::RFC2198_REDUNDANT) {
            Redundancy::Carried
        } else if self.features.has(Features::AUDIO_REDUNDANT) {
            Redundancy::Repeated
        } else {
            Redundancy::None
        }
    }

    /// Returns how the receiver lets a sender in.
    pub fn pairing(&self) -> Pairing {
        if self.flags & (ONE_TIME_PAIRING | PIN_REQUIRED) != 0 {
            Pairing::Pin
        } else if self.flags & PASSWORD_REQUIRED != 0 {
            Pairing::Password
        } else if self.airplay2() {
            Pairing::Transient
        } else {
            Pairing::None
        }
    }
}

#[cfg(test)]
#[path = "tests/device.rs"]
pub(crate) mod tests;
