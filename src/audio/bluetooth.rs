//! Bluetooth headphones and speakers that are paired with this computer but
//! not connected. macOS only.
//!
//! The user can pick such a device as an output. Plays then connects it, as
//! Control Center does, and plays through it when its output is ready. Only a
//! pick connects a device. The start of the app, or a device that disconnects,
//! does not.
//!
//! A paired device is listed under the id that macOS gives to its output after
//! the connection. The same pick is therefore valid before and after the
//! device connects.
//!
//! This works only in Plays.app, because its `Info.plist` states why it uses
//! Bluetooth. macOS stops a process that uses Bluetooth without a reason, such
//! as a test or a smoke run. Other processes list no devices. On Linux, the
//! desktop connects Bluetooth devices.

use std::sync::{Mutex, PoisonError};

use media::output::DeviceInfo;

/// What a paired device's output id starts and ends with, around its
/// address.
const ID_START: &str = "coreaudio:";
const ID_END: &str = ":output";

/// A paired device that plays sound.
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Paired {
    /// The Bluetooth address in the notation of macOS, such as
    /// `00-00-5e-00-53-01`.
    pub address: String,
    pub name: String,
}

/// Returns the id of the output that macOS creates when the device at
/// `address` connects.
pub fn output_id(address: &str) -> String {
    format!("{ID_START}{}{ID_END}", address.to_ascii_uppercase())
}

/// Returns the Bluetooth address in the output id `id`.
///
/// Returns `None` if `id` is not the id of a Bluetooth device.
pub fn address(id: &str) -> Option<&str> {
    let address = id.strip_prefix(ID_START)?.strip_suffix(ID_END)?;
    let bytes: Vec<&str> = address.split('-').collect();
    let is_address = bytes.len() == 6
        && bytes
            .iter()
            .all(|byte| byte.len() == 2 && byte.chars().all(|c| c.is_ascii_hexdigit()));
    is_address.then_some(address)
}

/// Returns the devices of `paired` that have no output in `outputs`, in the
/// form of outputs that the user can pick.
pub fn not_connected(paired: &[Paired], outputs: &[DeviceInfo]) -> Vec<DeviceInfo> {
    paired
        .iter()
        .map(|device| DeviceInfo {
            id: output_id(&device.address),
            name: device.name.clone(),
            bluetooth: true,
            built_in_speakers: false,
        })
        .filter(|device| !outputs.iter().any(|output| output.id == device.id))
        .collect()
}

/// Returns `true` if a device of this Bluetooth class plays sound.
///
/// `major` and `minor` are the two parts of the class. Headsets, headphones,
/// speakers, car audio, hi-fi audio and TV speakers play sound. Microphones,
/// set-top boxes and cameras do not count.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn plays_sound(major: u32, minor: u32) -> bool {
    /// The major class "Audio/Video". `PLAYS` holds its minor classes that
    /// play sound.
    const AUDIO: u32 = 0x04;
    const PLAYS: [u32; 8] = [0x01, 0x02, 0x05, 0x06, 0x07, 0x08, 0x0A, 0x0F];
    major == AUDIO && PLAYS.contains(&minor)
}

/// Returns the paired Bluetooth devices that play sound.
///
/// This call is slow. Do not call it on the UI thread.
pub fn paired() -> Vec<Paired> {
    FIRST.ask(os::paired)
}

/// Connects the paired device at `address`.
///
/// This call waits until the device is connected or the connection fails. Do
/// not call it on the UI thread.
pub fn connect(address: &str) -> Result<(), String> {
    FIRST.ask(|| os::connect(address))
}

/// The first call to Bluetooth has macOS ask the user whether Plays may
/// use it, and waits for the answer. Another made meanwhile, on another
/// thread, would have it ask again: the outputs listed again as a device
/// comes, or a device picked connected, as Plays starts.
static FIRST: Asking = Asking::new();

/// Calls that ask the user the first time, one at a time till one has
/// returned, as the user answered.
struct Asking {
    /// Whether one has returned.
    asked: Mutex<bool>,
}

impl Asking {
    const fn new() -> Self {
        Self {
            asked: Mutex::new(false),
        }
    }

    /// `call`, alone if none has returned yet: others wait for it. One that
    /// panics leaves the next alone in turn.
    fn ask<T>(&self, call: impl FnOnce() -> T) -> T {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if *asked {
            drop(asked);
            return call();
        }
        let answer = call();
        *asked = true;
        answer
    }
}

#[cfg(target_os = "macos")]
#[path = "bluetooth+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "bluetooth+linux.rs"]
mod os;

#[cfg(test)]
#[path = "tests/bluetooth.rs"]
mod tests;
