//! What the screen of a TV can show.
//!
//! A receiver describes its screen in the answer to `GET /info`, which works
//! before pairing. The answer has the largest picture size, the HDR formats
//! and the Dolby Vision profiles. If a TV does not describe its screen, treat
//! it as an SDR screen.

use std::net::SocketAddr;

use plist::{Dictionary, Value};

use crate::connection::{Connection, Request};
use crate::device::Device;
use crate::property_list::brief_dictionary;

/// A format for high dynamic range (HDR).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hdr {
    /// HDR10.
    Hdr10,
    /// Hybrid log-gamma (HLG).
    Hlg,
    /// Dolby Vision.
    DolbyVision,
}

impl Hdr {
    /// From an `HDRMode`: `HDR10`, `HLG` or `DoVi`. `SDR`, and `HDR`, which
    /// says no more than that, name none.
    fn named(mode: &str) -> Option<Self> {
        match mode {
            "HDR10" => Some(Self::Hdr10),
            "HLG" => Some(Self::Hlg),
            "DoVi" => Some(Self::DolbyVision),
            _ => None,
        }
    }
}

/// The screen of a TV.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Screen {
    /// The width and height of the largest picture that the TV plays, in
    /// pixels. It can be larger than the current resolution of the screen.
    pub max_size: Option<(u32, u32)>,
    /// The HDR formats that the screen shows, in the order of the TV.
    pub hdr: Vec<Hdr>,
    /// The numbers of the Dolby Vision profiles that the TV decodes. The list
    /// is empty if the TV names none.
    pub dolby_vision: Vec<u8>,
}

impl Screen {
    /// The port that almost every TV uses for AirPlay. With it, you can ask a
    /// TV at a known address without a [`Browser`](crate::Browser).
    pub const PORT: u16 = 7000;

    /// Asks `device` about its screen, on a new connection.
    ///
    /// Returns `None` if the device cannot be reached, or does not describe
    /// its screen.
    pub fn ask(device: &Device) -> Option<Self> {
        Self::ask_at(&device.addresses)
    }

    /// Asks the receiver at the first of the `addresses` that accepts a
    /// connection.
    ///
    /// Returns `None` if there is no receiver, or if it does not describe its
    /// screen.
    pub fn ask_at(addresses: &[SocketAddr]) -> Option<Self> {
        let info = Connection::open(addresses).and_then(|mut connection| {
            connection
                .exchange(Request::http("GET", "/info"))
                .and_then(|answer| answer.dictionary())
        });
        match info {
            Ok(info) => {
                log::debug!(
                    "airplay: what {addresses:?} says it is: {}",
                    brief_dictionary(&info)
                );
                Self::from_info(&info)
            }
            Err(err) => {
                log::debug!("airplay: nothing at {addresses:?} says what it shows: {err}");
                None
            }
        }
    }

    /// Reads the first display in the answer to `GET /info`. Returns `None` if
    /// there is no display in it.
    pub fn from_info(info: &Dictionary) -> Option<Self> {
        let display = info.get("displays")?.as_array()?.first()?.as_dictionary()?;
        let pixels =
            |width: &str, height: &str| Some((number(display, width)?, number(display, height)?));
        let max_size = pixels("widthPixelsMax", "heightPixelsMax")
            .or_else(|| pixels("widthPixels", "heightPixels"));
        let listed = display
            .get("HDRSupportedModes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_dictionary);
        let mut hdr = Vec::new();
        let mut dolby_vision = Vec::new();
        for mode in listed.chain(display.get("HDRInfo").and_then(Value::as_dictionary)) {
            let named = mode
                .get("HDRMode")
                .and_then(Value::as_string)
                .and_then(Hdr::named);
            if let Some(named) = named
                && !hdr.contains(&named)
            {
                hdr.push(named);
            }
            if named == Some(Hdr::DolbyVision) {
                let codecs = mode
                    .get("codecStrings")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_string);
                for profile in codecs.filter_map(dolby_vision_profile) {
                    if !dolby_vision.contains(&profile) {
                        dolby_vision.push(profile);
                    }
                }
            }
        }
        Some(Self {
            max_size,
            hdr,
            dolby_vision,
        })
    }
}

/// The Dolby Vision profile a codec string names: the second of its three
/// parts, as `dvhe.05.09` and `hev1.08.09` (profile 8, on HEVC) do.
fn dolby_vision_profile(codec: &str) -> Option<u8> {
    let mut parts = codec.split('.');
    let (Some(_), Some(profile), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    profile.parse().ok()
}

/// A count of pixels, which is more than none.
fn number(dictionary: &Dictionary, key: &str) -> Option<u32> {
    let value = dictionary.get(key)?.as_unsigned_integer()?;
    u32::try_from(value).ok().filter(|value| *value > 0)
}

#[cfg(test)]
#[path = "tests/screen.rs"]
mod tests;
