//! Paired Bluetooth devices on macOS, through the IOBluetooth framework.

use objc2::msg_send;
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSBundle, NSString};
use objc2_io_bluetooth::IOBluetoothDevice;

use super::{Paired, plays_sound};

/// What macOS wants an app that uses Bluetooth to say it's for.
const USAGE_KEY: &str = "NSBluetoothAlwaysUsageDescription";

/// Returns `true` if this process can use Bluetooth.
///
/// The `Info.plist` of the app must state a reason, as the one of Plays.app
/// does. macOS stops a process that uses Bluetooth without a reason.
pub fn may_use() -> bool {
    autoreleasepool(|_| {
        NSBundle::mainBundle()
            .objectForInfoDictionaryKey(&NSString::from_str(USAGE_KEY))
            .is_some()
    })
}

/// `device`'s name, which it may not have, though its binding says it
/// always does.
fn name(device: &IOBluetoothDevice) -> Option<String> {
    // SAFETY: a device answers `name` with an NSString or nil.
    let name: Option<Retained<NSString>> = unsafe { msg_send![device, name] };
    name.map(|name| name.to_string())
}

/// Returns the paired devices that play sound, or an empty list if this
/// process cannot use Bluetooth.
pub fn paired() -> Vec<Paired> {
    if !may_use() {
        return Vec::new();
    }
    autoreleasepool(|_| {
        // SAFETY: IOBluetooth's own list, of devices.
        let Some(devices) = (unsafe { IOBluetoothDevice::pairedDevices() }) else {
            return Vec::new();
        };
        devices
            .iter()
            .filter_map(|device| device.downcast::<IOBluetoothDevice>().ok())
            .filter(|device| {
                // SAFETY: plain values of a paired device.
                let (major, minor) =
                    unsafe { (device.deviceClassMajor(), device.deviceClassMinor()) };
                plays_sound(major, minor)
            })
            .filter_map(|device| {
                // SAFETY: as above.
                let address = unsafe { device.addressString() }?.to_string();
                Some(Paired {
                    name: name(&device)?,
                    address,
                })
            })
            .collect()
    })
}

/// Connects the paired device at `address`, and waits for the result.
pub fn connect(address: &str) -> Result<(), String> {
    if !may_use() {
        return Err("only Plays.app may use Bluetooth".into());
    }
    // SAFETY: a device for any address IOBluetooth takes, or none;
    // `openConnection` waits for it and returns an IOReturn.
    let status = autoreleasepool(|_| unsafe {
        IOBluetoothDevice::deviceWithAddressString(Some(&NSString::from_str(address)))
            .map(|device| device.openConnection())
    });
    match status {
        Some(0) => Ok(()),
        None => Err(format!("no device at {address}")),
        Some(status) => Err(format!("{address} didn't connect (IOReturn {status:#x})")),
    }
}
