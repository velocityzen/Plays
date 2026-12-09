//! What's listed to pick where sound plays, as the menu bar, a block's cast
//! menu and Settings all list it: every output connected, then the one
//! picked while it isn't, as its sound waits for it; and the devices to
//! cast to, then the one cast to while it isn't found.

use crate::cast::Device;
use crate::media::output::DeviceInfo;
use crate::settings::AudioDevice;

/// The app's output, while none is picked.
pub const SYSTEM_DEFAULT: &str = "System Default";
/// What an output picked that isn't connected says beside its name.
pub const NOT_CONNECTED: &str = "Not Connected";
/// What the speakers of the screen a block's window is on say, while the
/// block plays through them.
pub const FOLLOWS_SCREEN: &str = "Follows the Screen";

/// An output to list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// It, as it's picked.
    pub device: AudioDevice,
    /// What the system says of it, while it's connected.
    pub connected: Option<DeviceInfo>,
    /// It's the one picked, or the speakers followed.
    pub checked: bool,
    /// It's the screen's speakers followed, with none picked.
    pub follows: bool,
}

impl Output {
    /// What it says beside its name: that it isn't connected, or that
    /// it's the screen's speakers followed.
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

/// Each output connected, `connected`, then `picked` while it isn't:
/// `picked` checked, or else, with none picked, `follows`, the speakers of
/// the screen a block's window is on, while they're connected.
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

/// The devices to cast to: those `found`, then the one cast to, `cast_to`,
/// while it isn't found, as it plays on.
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
