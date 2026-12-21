//! The player: started with the clip, its window put where and as big as
//! asked and brought to the front through Accessibility, and quit.

use std::ffi::{OsString, c_void};
use std::fs::File;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr::{self, NonNull};

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGSize,
};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;

use crate::input::wait;

/// How long a player has to quit before it's killed, in seconds.
const QUIT: f64 = 5.0;

/// A player started.
pub struct Started {
    child: Child,
    pub pid: i32,
}

impl Started {
    /// `program`, with `args` and then `clip`, its environment `env` on
    /// top of this one's, what it writes going to `log`.
    pub fn new(
        program: &Path,
        args: &[OsString],
        env: &[(OsString, OsString)],
        clip: &Path,
        log: &Path,
    ) -> Result<Self, String> {
        let log = File::create(log).map_err(|err| format!("{}: {err}", log.display()))?;
        let err = log.try_clone().map_err(|err| err.to_string())?;
        let child = Command::new(program)
            .args(args)
            .arg(clip)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(err)
            .spawn()
            .map_err(|err| format!("{}: {err}", program.display()))?;
        let pid = i32::try_from(child.id()).map_err(|err| err.to_string())?;
        Ok(Self { child, pid })
    }

    /// Whether it has quit.
    pub fn has_quit(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Asked to quit, as Quit in its menu does, and killed if it hasn't
    /// in a few seconds.
    pub fn quit(mut self) {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(self.pid) {
            app.terminate();
        }
        let mut waited = 0.0;
        while waited < QUIT && !self.has_quit() {
            wait(0.1);
            waited += 0.1;
        }
        if !self.has_quit() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The front window of the process `pid` put at `at`, `size` big, in points
/// from the top left of the main display.
pub fn place(pid: i32, at: (f64, f64), size: (f64, f64)) -> Result<(), String> {
    let window = front_window(pid)?;
    let mut point = CGPoint::new(at.0, at.1);
    let mut extent = CGSize::new(size.0, size.1);
    // SAFETY: each value made from a point or a size of the type it says,
    // which outlives the call.
    let (position, size) = unsafe {
        (
            AXValue::new(
                AXValueType::CGPoint,
                NonNull::from(&mut point).cast::<c_void>(),
            ),
            AXValue::new(
                AXValueType::CGSize,
                NonNull::from(&mut extent).cast::<c_void>(),
            ),
        )
    };
    let (Some(position), Some(size)) = (position, size) else {
        return Err("couldn't make the window's place and size".to_owned());
    };
    set(&window, "AXSize", &size)?;
    set(&window, "AXPosition", &position)?;
    set(&window, "AXSize", &size)
}

/// The process `pid` made the one in front, its windows above others'.
pub fn bring_to_front(pid: i32) -> Result<(), String> {
    // SAFETY: an element for a process, which may or may not be running.
    let app = unsafe { AXUIElement::new_application(pid) };
    set(&app, "AXFrontmost", CFBoolean::new(true))
}

/// Whether the process `pid` is the one in front, the one keys go to.
pub fn is_in_front(pid: i32) -> bool {
    // SAFETY: an element for a process, which may or may not be running.
    let app = unsafe { AXUIElement::new_application(pid) };
    attribute(&app, "AXFrontmost")
        .ok()
        .and_then(|front| front.downcast::<CFBoolean>().ok())
        .is_some_and(|front| front.as_bool())
}

/// Whether this process may post input and read the screen, and if not,
/// which it lacks.
pub fn permitted() -> Result<(), String> {
    // SAFETY: plain questions of the system.
    let input = unsafe { objc2_application_services::AXIsProcessTrusted() };
    let screen = objc2_core_graphics::CGPreflightScreenCaptureAccess();
    let mut missing = Vec::new();
    if !input {
        missing.push("Accessibility");
    }
    if !screen {
        missing.push("Screen Recording");
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the app this runs from needs {} in System Settings → Privacy & Security",
        missing.join(" and ")
    ))
}

/// Nothing runs with the session's screen locked: its windows can't be
/// placed, brought to the front or taken. Said so, to unlock it.
pub fn unlocked() -> Result<(), String> {
    // SAFETY: the session's dictionary is keyed by strings.
    let session = CGSessionCopyCurrentDictionary().map(|session| unsafe {
        CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(session)
    });
    unlocked_in(session.as_deref())
}

/// As `unlocked`, the session's dictionary `session`, if there is one.
fn unlocked_in(session: Option<&CFDictionary<CFString, CFType>>) -> Result<(), String> {
    if session.is_some_and(locked) {
        return Err("the screen is locked: unlock it and run again".to_owned());
    }
    Ok(())
}

/// Whether `session`, the session's dictionary, says its screen is locked.
fn locked(session: &CFDictionary<CFString, CFType>) -> bool {
    session
        .get(&CFString::from_static_str("CGSSessionScreenIsLocked"))
        .is_some_and(|value| {
            let flag = value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool);
            let number = || {
                (value.downcast_ref::<CFNumber>())
                    .and_then(CFNumber::as_i64)
                    .map(|number| number != 0)
            };
            flag.or_else(number).unwrap_or(false)
        })
}

/// The process `pid`'s front window.
fn front_window(pid: i32) -> Result<CFRetained<AXUIElement>, String> {
    // SAFETY: an element for a process, which may or may not be running.
    let app = unsafe { AXUIElement::new_application(pid) };
    let windows = attribute(&app, "AXWindows")?
        .downcast::<CFArray>()
        .map_err(|_| "its windows aren't a list")?;
    if windows.count() == 0 {
        return Err("it has no window".to_owned());
    }
    // SAFETY: the list holds elements, and index 0 is in it; the element
    // is retained to outlive the list.
    let window = unsafe {
        let window = windows.value_at_index(0).cast::<AXUIElement>();
        CFRetained::retain(NonNull::new(window.cast_mut()).ok_or("its window is missing")?)
    };
    Ok(window)
}

/// `element`'s attribute `name`.
fn attribute(element: &AXUIElement, name: &str) -> Result<CFRetained<CFType>, String> {
    let mut value: *const CFType = ptr::null();
    // SAFETY: the value is written where it points, and owned by the caller.
    let error = unsafe {
        element.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value))
    };
    match NonNull::new(value.cast_mut()) {
        // SAFETY: copied for the caller, which releases it.
        Some(value) if error == AXError::Success => Ok(unsafe { CFRetained::from_raw(value) }),
        _ => Err(format!("{name} couldn't be read ({})", error.0)),
    }
}

/// `element`'s attribute `name` set to `value`.
fn set(element: &AXUIElement, name: &str, value: &CFType) -> Result<(), String> {
    // SAFETY: setting an attribute to a value of the type it takes.
    let error = unsafe { element.set_attribute_value(&CFString::from_str(name), value) };
    if error == AXError::Success {
        Ok(())
    } else {
        Err(format!("{name} couldn't be set ({})", error.0))
    }
}

#[cfg(test)]
#[path = "tests/player+macos.rs"]
mod tests;
