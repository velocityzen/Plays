//! Finds receivers with mDNS.
//!
//! Receivers announce the services `_airplay._tcp` and `_raop._tcp`. The
//! browser combines the two records of one receiver by its id. It leaves out
//! the AirPlay Receiver of macOS on this computer. Other receivers on this
//! computer, such as an emulated TV, are included.

use std::net::IpAddr;

use network::events::Receiver;
use network::mdns::{self, Protocol};

use crate::device::{Device, Record, normalize_id};
use crate::error::Result;

/// A change in the list of receivers.
pub type Found = network::Found<Device>;

/// Which of `AirPlay::SERVICES` a record is of.
const AIRPLAY: usize = 0;
const RAOP: usize = 1;

/// Receivers, as their records make them.
struct AirPlay;

impl Protocol for AirPlay {
    type Device = Device;

    const NAME: &'static str = "airplay";
    const SERVICES: &'static [&'static str] = &["_airplay._tcp.local.", "_raop._tcp.local."];

    /// The receiver's id a record names: an AirPlay record's `deviceid`,
    /// or the MAC address before the `@` of a RAOP record's name.
    fn id(service: usize, record: &Record) -> Option<String> {
        match service {
            AIRPLAY => record.txt("deviceid").map(normalize_id),
            _ => record
                .instance
                .split_once('@')
                .map(|(mac, _)| normalize_id(mac)),
        }
    }

    fn device(records: &[Option<&Record>]) -> Option<Device> {
        let device = Device::from_records(*records.get(AIRPLAY)?, *records.get(RAOP)?)?;
        (!this_computers_own(&device)).then_some(device)
    }

    fn claiming(mut device: Device, id: &str) -> Device {
        id.clone_into(&mut device.id);
        device
    }
}

/// Whether `device` is this computer's own AirPlay Receiver, where what
/// plays here would play here again: a Mac, or one that says no model, at
/// one of this computer's addresses.
fn this_computers_own(device: &Device) -> bool {
    let a_mac = device.model.is_empty()
        || ["Mac", "iMac"]
            .iter()
            .any(|mac| device.model.starts_with(mac));
    a_mac && device.is_at(&this_computer())
}

/// This computer's addresses on its networks, where its own AirPlay
/// Receiver is found; looked up each time, as they change.
fn this_computer() -> Vec<IpAddr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|interface| !interface.is_loopback())
        .map(|interface| interface.ip())
        .collect()
}

/// Finds receivers in the background.
///
/// The search stops when the browser is dropped.
pub struct Browser {
    /// Searches till it's dropped.
    _search: mdns::Browser<AirPlay>,
}

impl Browser {
    /// Starts to search.
    ///
    /// The receiver gets each change, however late it reads. Keep a
    /// [`Devices`](crate::Devices) from them to have a list.
    ///
    /// # Errors
    ///
    /// Returns an error if the network cannot be used, or if a thread cannot
    /// start.
    pub fn start() -> Result<(Self, Receiver<Found>)> {
        let (search, found) = mdns::Browser::start()?;
        Ok((Self { _search: search }, found))
    }

    /// As `start`, with mDNS on `port`: a test's.
    #[cfg(test)]
    pub(crate) fn start_on(port: u16) -> Result<(Self, Receiver<Found>)> {
        let (search, found) = mdns::Browser::start_on(port)?;
        Ok((Self { _search: search }, found))
    }
}

#[cfg(test)]
#[path = "tests/browser.rs"]
mod tests;
