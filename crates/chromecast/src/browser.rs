//! Finds Cast devices with mDNS. Their service type is `_googlecast._tcp`.

use network::events::Receiver;
use network::mdns::{self, Protocol};

use crate::device::{Device, Record};
use crate::error::{Error, Result};

/// A change in the list of devices. A device also counts as changed when it
/// shows a different application.
pub type Found = network::Found<Device>;

/// What a device is advertised as.
pub(crate) const SERVICE: &str = "_googlecast._tcp.local.";

/// Devices, as their records make them.
struct Cast;

impl Protocol for Cast {
    type Device = Device;

    const NAME: &'static str = "chromecast";
    const SERVICES: &'static [&'static str] = &[SERVICE];

    fn id(_: usize, record: &Record) -> Option<String> {
        record.txt("id").map(str::to_owned)
    }

    fn device(records: &[Option<&Record>]) -> Option<Device> {
        Device::from_record(records.first().copied().flatten()?)
    }

    fn claiming(mut device: Device, id: &str) -> Device {
        id.clone_into(&mut device.id);
        device
    }
}

/// Finds devices in the background.
///
/// The search stops when the browser is dropped.
pub struct Browser {
    /// Searches till it's dropped.
    _search: mdns::Browser<Cast>,
}

impl Browser {
    /// Starts to search.
    ///
    /// The receiver gets each change, however late it reads. Keep a
    /// [`Devices`](crate::Devices) from them to have a list.
    ///
    /// # Errors
    ///
    /// Returns an error if mDNS or a thread cannot start.
    pub fn start() -> Result<(Self, Receiver<Found>)> {
        let (search, found) = mdns::Browser::start().map_err(|err| match err {
            mdns::Error::Mdns(err) => Error::protocol(err.to_string()),
            mdns::Error::Io(err) => Error::Io(err),
        })?;
        Ok((Self { _search: search }, found))
    }
}

#[cfg(test)]
#[path = "tests/browser.rs"]
mod tests;
