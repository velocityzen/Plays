//! A Cast device, as its mDNS record describes it.

use std::net::SocketAddr;

use network::Identified;
pub use network::mdns::Record;

/// The features of a device, as a set of bits. They come from the `ca`
/// property of the record.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Capabilities(pub u32);

impl Capabilities {
    /// The device shows video.
    pub const VIDEO_OUT: u32 = 1 << 0;
    /// The device has a video input, such as a camera.
    pub const VIDEO_IN: u32 = 1 << 1;
    /// The device plays sound.
    pub const AUDIO_OUT: u32 = 1 << 2;
    /// The device has an audio input, such as a microphone.
    pub const AUDIO_IN: u32 = 1 << 3;
    /// The device is in developer mode.
    pub const DEV_MODE: u32 = 1 << 4;
    /// The device is a group of speakers that play together.
    pub const GROUP: u32 = 1 << 5;

    /// Returns `true` if at least one of the bits in `bit` is set.
    pub fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }
}

/// A Cast device on the network.
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    /// The id of the device. It stays the same when the name or the address
    /// changes.
    pub id: String,
    /// The name that the user gave the device.
    pub name: String,
    /// The model of the device, such as `Chromecast Ultra`.
    pub model: String,
    /// The features of the device.
    pub capabilities: Capabilities,
    /// The addresses of the device, in the order to try them. A device on
    /// several networks has an address on each, and not all of them can be
    /// reached.
    pub addresses: Vec<SocketAddr>,
    /// The name of the application that the device shows now, if it reports
    /// one.
    pub showing: Option<String>,
}

impl Identified for Device {
    fn id(&self) -> &str {
        &self.id
    }
}

/// A TXT property of `record`, unless it's empty, which a device says of
/// what it doesn't have.
fn get<'a>(record: &'a Record, key: &str) -> Option<&'a str> {
    record.txt(key).filter(|value| !value.is_empty())
}

impl Device {
    /// Reads a device from its mDNS record.
    ///
    /// Returns `None` if the record does not describe a complete device.
    pub fn from_record(record: &Record) -> Option<Self> {
        let addresses = record.socket_addresses();
        if addresses.is_empty() {
            return None;
        }
        Some(Self {
            id: get(record, "id")?.to_owned(),
            name: network::shown_name(get(record, "fn").unwrap_or(&record.instance)),
            model: get(record, "md").unwrap_or_default().to_owned(),
            capabilities: Capabilities(
                get(record, "ca")
                    .and_then(|ca| ca.parse().ok())
                    .unwrap_or_default(),
            ),
            addresses,
            showing: get(record, "rs").map(str::to_owned),
        })
    }

    /// Returns `true` if the device shows video, such as a TV.
    pub fn shows_video(&self) -> bool {
        self.capabilities.has(Capabilities::VIDEO_OUT)
    }

    /// Returns `true` if the device plays sound.
    pub fn plays_audio(&self) -> bool {
        self.capabilities.has(Capabilities::AUDIO_OUT)
    }

    /// Returns `true` if the device is a group of speakers.
    pub fn is_group(&self) -> bool {
        self.capabilities.has(Capabilities::GROUP)
    }
}

#[cfg(test)]
#[path = "tests/device.rs"]
pub(crate) mod tests;
