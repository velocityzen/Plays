//! The lists of outputs and cast devices that the user can pick from.
//!
//! The menu bar, the cast menu of a block and Settings show the same lists. A
//! list of outputs has each connected output. The picked output stays in the
//! list while it is not connected, because its sound waits for it. A list of
//! cast devices has each device that was found, and the device that a block is
//! cast to.

use crate::cast::Device;
use crate::settings::AudioDevice;
use media::output::DeviceInfo;

/// The name of the app's output while no device is picked.
pub const SYSTEM_DEFAULT: &str = "System Default";
/// The note beside the name of a picked output that is not connected.
pub const NOT_CONNECTED: &str = "Not Connected";
/// The note beside the speakers of a screen, while a block follows the screen
/// of its window and plays through them.
pub const FOLLOWS_SCREEN: &str = "Follows the Screen";

/// An output in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// The device to save in the settings when the user picks this output.
    pub device: AudioDevice,
    /// What the system reports about the device. `None` if it is not
    /// connected.
    pub connected: Option<DeviceInfo>,
    /// Whether the list shows a check mark. This is the picked output or, if
    /// none is picked, the speakers of the screen.
    pub checked: bool,
    /// Whether sound plays here only because the block follows the screen of
    /// its window.
    pub follows: bool,
}

impl Output {
    /// Returns the note to show beside the name: [`NOT_CONNECTED`],
    /// [`FOLLOWS_SCREEN`] or none.
    pub fn note(&self) -> Option<&'static str> {
        if self.connected.is_none() {
            Some(NOT_CONNECTED)
        } else if self.follows {
            Some(FOLLOWS_SCREEN)
        } else {
            None
        }
    }
}

/// Returns the outputs to list.
///
/// The list has each output of `connected`. If `picked` is not connected, it
/// is added at the end. `follows` is the device with the speakers of the
/// screen that the window is on. It has the check mark only if `picked` is
/// `None` and the device is connected.
pub fn outputs(
    connected: &[DeviceInfo],
    picked: Option<&AudioDevice>,
    follows: Option<&AudioDevice>,
) -> Vec<Output> {
    let follows = follows.filter(|_| picked.is_none());
    let mut outputs: Vec<Output> = connected
        .iter()
        .map(|info| {
            let is = |device: Option<&AudioDevice>| device.is_some_and(|d| d.id == info.id);
            Output {
                device: AudioDevice {
                    id: info.id.clone(),
                    name: info.name.clone(),
                },
                connected: Some(info.clone()),
                checked: is(picked) || is(follows),
                follows: is(follows),
            }
        })
        .collect();
    if let Some(picked) = picked
        && !connected.iter().any(|info| info.id == picked.id)
    {
        outputs.push(Output {
            device: picked.clone(),
            connected: None,
            checked: true,
            follows: false,
        });
    }
    outputs
}

/// Returns the cast devices to list.
///
/// The list has each device of `found`. If `cast_to`, the device that a block
/// is cast to, is not among them, it is added at the end, because the cast
/// continues.
pub fn devices(mut found: Vec<Device>, cast_to: Option<&Device>) -> Vec<Device> {
    if let Some(cast_to) = cast_to
        && !found.iter().any(|device| device.is(cast_to))
    {
        found.push(cast_to.clone());
    }
    found
}

#[cfg(test)]
#[path = "tests/outputs.rs"]
mod tests;
