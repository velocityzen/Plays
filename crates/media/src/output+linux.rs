//! The device functions for Linux and other systems without CoreAudio.
//!
//! ALSA is the sound system of Linux. Its library prints messages while it
//! lists the outputs, and this module sends them to the log. The other
//! functions report that nothing more is known about a device.

use super::{DeviceInfo, listed};

/// Returns every connected output device that can play. Messages from the ALSA
/// library go to the debug log.
pub fn devices() -> Vec<DeviceInfo> {
    #[cfg(target_os = "linux")]
    {
        let (devices, said) = alsa_said(listed);
        for line in said.lines() {
            log::debug!("ALSA, listing the outputs: {line}");
        }
        devices
    }
    #[cfg(not(target_os = "linux"))]
    listed()
}

/// Runs `f`, and returns its result with the messages that the ALSA library
/// reported during the call.
///
/// Without this, the library prints its messages to stderr. Some devices in
/// the list cannot be opened, and the library reports that although nothing is
/// wrong. The error handler of the library belongs to one thread and stays
/// set, so `f` runs on a new thread.
#[cfg(target_os = "linux")]
pub fn alsa_said<T: Send>(f: impl FnOnce() -> T + Send) -> (T, String) {
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let said = alsa::Output::local_error_handler().ok();
                let value = f();
                let said = said.map(|said| said.borrow().to_string());
                (value, said.unwrap_or_default())
            })
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// Returns `false`. On these systems, the description that `cpal` gives tells
/// whether a device uses Bluetooth.
pub fn is_bluetooth(_: &str) -> bool {
    false
}

/// Returns `false`. Only macOS reports which device is the built-in speakers.
pub fn is_built_in_speakers(_: &str) -> bool {
    false
}

/// Returns 0. Only macOS reports this latency.
pub fn device_latency(_: &cpal::Device) -> u32 {
    0
}

/// Does nothing. These systems do not report changes, so read the list of
/// devices again when you show it.
pub fn watch_devices(changed: Box<dyn Fn() + Send + Sync>) {
    drop(changed);
}
