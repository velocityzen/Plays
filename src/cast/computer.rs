//! This computer's name, as people know it: on macOS the name Sharing
//! settings give it (the System Configuration framework's computer name),
//! elsewhere its host name, up to the first dot.

/// What this computer is called, or "Plays" where the system won't say.
pub fn name() -> String {
    let named = platform_name()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty());
    named.unwrap_or_else(|| "Plays".to_owned())
}

#[cfg(target_os = "macos")]
fn platform_name() -> Option<String> {
    use std::ffi::c_void;

    use core_foundation::base::TCFType as _;
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        fn SCDynamicStoreCopyComputerName(store: *const c_void, encoding: *mut u32) -> CFStringRef;
    }

    // SAFETY: no store asks the system's own; no encoding is asked for.
    let name = unsafe { SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut()) };
    // SAFETY: a name copied is the caller's to release, as the wrapper does.
    (!name.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(name) }.to_string())
}

#[cfg(not(target_os = "macos"))]
fn platform_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is as long as the length given, and gethostname
    // writes no more than that.
    let got = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if got != 0 {
        return None;
    }
    let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    let host = String::from_utf8_lossy(&buffer[..end]);
    host.split('.').next().map(str::to_owned)
}

#[cfg(test)]
#[path = "tests/computer.rs"]
mod tests;
