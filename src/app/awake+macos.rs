use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};

use super::Awake;

const ASSERTION_LEVEL_ON: u32 = 255;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

/// A power assertion, which is a request to macOS to stay awake. It holds the
/// id of the assertion.
pub struct Hold(u32);

/// Asks macOS to keep the computer or the screen awake.
///
/// Returns `None` for [`Awake::Nothing`], or if macOS refuses. Pass the result
/// to [`release`] to end the request.
pub async fn hold(awake: Awake) -> Option<Hold> {
    let (kind, name) = match awake {
        Awake::Nothing => return None,
        Awake::Computer => ("PreventUserIdleSystemSleep", "Playing sound"),
        Awake::Screen => ("PreventUserIdleDisplaySleep", "Playing a video"),
    };
    let (kind, name) = (CFString::new(kind), CFString::new(name));
    let mut id = 0;
    // SAFETY: both strings live through the call, and `id` is written
    // only on success.
    let status = unsafe {
        IOPMAssertionCreateWithName(
            kind.as_concrete_TypeRef(),
            ASSERTION_LEVEL_ON,
            name.as_concrete_TypeRef(),
            &mut id,
        )
    };
    if status != 0 {
        log::warn!("could not keep awake: IOKit error {status:#x}");
        return None;
    }
    Some(Hold(id))
}

/// Ends the request, so that the system can sleep again.
pub async fn release(hold: Hold) {
    // SAFETY: the id came from `IOPMAssertionCreateWithName`, once.
    unsafe { IOPMAssertionRelease(hold.0) };
}
