//! ALSA, whose alsa-lib says what it finds wrong as the outputs are
//! listed; and outputs that aren't asked more than cpal asks, nor watched.

use super::{DeviceInfo, listed};

/// Every output device connected now that can play, what alsa-lib says
/// meanwhile logged.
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

/// What `f` returns, and what alsa-lib said while it ran, which it would
/// print to stderr otherwise: opening each device ALSA lists fails for
/// some, a card's surround outputs on one with no channel map to match
/// them, and alsa-lib prints why though nothing is wrong. Its hook for that
/// is the thread's and stays once set, so `f` runs on a thread of its own.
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

/// No: cpal's description says.
pub fn is_bluetooth(_: &str) -> bool {
    false
}

/// No: only macOS says which are the computer's own speakers.
pub fn is_built_in_speakers(_: &str) -> bool {
    false
}

/// 0: only macOS says.
pub fn device_latency(_: &cpal::Device) -> u32 {
    0
}

/// Nothing: the list is read again when it's shown.
pub fn watch_devices(changed: Box<dyn Fn() + Send + Sync>) {
    drop(changed);
}
