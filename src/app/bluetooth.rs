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
    os::paired()
}

/// Connect the paired device at `address`. Waits until it is, or it
/// couldn't be, so not for the UI thread.
pub fn connect(address: &str) -> Result<(), String> {
    os::connect(address)
}

// objc's message macros test a `cargo-clippy` feature this crate doesn't have.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
#[path = "bluetooth+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "bluetooth+linux.rs"]
mod os;

#[cfg(test)]
#[path = "tests/bluetooth.rs"]
mod tests;
