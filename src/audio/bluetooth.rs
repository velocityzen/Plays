//! Bluetooth headphones and speakers paired with this computer, as outputs
//! while they aren't connected (macOS): listed under the id macOS gives
//! their output once they are (`coreaudio:`, their address, `:output`), so
//! a device picked is the same one either way. Picking one connects it, as
//! Control Center does, and its sound goes there once its output is up.
//! Nothing else connects one: not starting the app, nor it going away.
//!
//! Only in Plays.app, whose Info.plist says what it uses Bluetooth for:
//! macOS stops a process that uses it without saying, as tests and smoke
//! runs would be. Elsewhere none are listed; on Linux they're connected
//! from the desktop.

use std::sync::{Mutex, PoisonError};

use crate::media::output::DeviceInfo;

/// What a paired device's output id starts and ends with, around its
/// address.
const ID_START: &str = "coreaudio:";
const ID_END: &str = ":output";

/// A device paired with this computer that plays sound.
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Paired {
    /// As macOS writes it: `00-00-5e-00-53-01`.
    pub address: String,
    pub name: String,
}

/// The id of the output macOS makes for the device at `address` once it's
/// connected.
pub fn output_id(address: &str) -> String {
    format!("{ID_START}{}{ID_END}", address.to_ascii_uppercase())
}

/// The address of the Bluetooth device output `id` is, if it's one's.
pub fn address(id: &str) -> Option<&str> {
    let address = id.strip_prefix(ID_START)?.strip_suffix(ID_END)?;
    let bytes: Vec<&str> = address.split('-').collect();
    let is_address = bytes.len() == 6
        && bytes
            .iter()
            .all(|byte| byte.len() == 2 && byte.chars().all(|c| c.is_ascii_hexdigit()));
    is_address.then_some(address)
}

/// The `paired` devices whose outputs aren't among `outputs`, as outputs to
/// pick.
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

/// Whether a device of this class (its major and minor parts) plays sound:
/// headsets, headphones, speakers, car and hi-fi audio, a TV's speakers.
/// Not microphones, set-top boxes or cameras.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn plays_sound(major: u32, minor: u32) -> bool {
    /// Audio/Video, and its minor classes that play sound.
    const AUDIO: u32 = 0x04;
    const PLAYS: [u32; 8] = [0x01, 0x02, 0x05, 0x06, 0x07, 0x08, 0x0A, 0x0F];
    major == AUDIO && PLAYS.contains(&minor)
}

/// The Bluetooth devices paired with this computer that play sound. Slow,
/// so not for the UI thread.
pub fn paired() -> Vec<Paired> {
    FIRST.ask(os::paired)
}

/// Connect the paired device at `address`. Waits until it is, or it
/// couldn't be, so not for the UI thread.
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
