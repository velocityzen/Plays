//! The refresh rates of screens on macOS, with Core Graphics.
//!
//! Core Graphics lets any thread ask for the modes of a screen and set one. It
//! undoes the change when the process ends, however that happens.

use std::ptr;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained};
use objc2_core_graphics::{
    CGBeginDisplayConfiguration, CGCancelDisplayConfiguration, CGCompleteDisplayConfiguration,
    CGConfigureDisplayWithDisplayMode, CGConfigureOption, CGDisplayCopyAllDisplayModes,
    CGDisplayCopyDisplayMode, CGDisplayMode, CGError, kCGDisplayShowDuplicateLowResolutionModes,
};

use super::Named;
use super::fitting::{Mode, Modes};
use super::matching::System;
use crate::screens::Screen;

/// The bits of a mode's flags in which modes for the same picture can differ:
/// valid (0x1), safe (0x2) and default (0x4) say nothing about the picture.
const NOT_THE_PICTURE: u32 = 0x7;

/// The screens as Core Graphics has them. The name of a screen is its
/// `CGDirectDisplayID` as text.
#[derive(Default)]
pub struct Native;

impl Native {
    /// Returns `true`, because each Mac can do this.
    pub fn possible_here() -> Option<bool> {
        Some(true)
    }

    /// Returns `true`. Nothing asks, because the answer is known.
    pub fn ask_possible() -> bool {
        true
    }
}

impl Named for Native {
    fn name(&mut self, screen: &Screen) -> Option<String> {
        Some(screen.id.to_string())
    }
}

impl System for Native {
    fn modes(&mut self, screen: &str) -> Option<Modes> {
        let id = screen.parse().ok()?;
        let now = CGDisplayCopyDisplayMode(id)?;
        let all = alike(id, &now)?.iter().map(|other| mode(other)).collect();
        Some(Modes {
            now: mode(&now),
            all,
        })
    }

    fn set(&mut self, screen: &str, wanted: Mode) -> Result<(), String> {
        let id = screen.parse().map_err(|_| "no such screen")?;
        let now = CGDisplayCopyDisplayMode(id).ok_or("no such screen")?;
        let modes = alike(id, &now).ok_or("it has no modes")?;
        let to = (modes.iter())
            .find(|other| mode(other).id == wanted.id)
            .ok_or("no such mode")?;
        let mut change = ptr::null_mut();
        // SAFETY: Core Graphics writes the change where it is told, and no
        // other thread uses it. Completing or canceling it lets go of it.
        unsafe {
            succeeded(CGBeginDisplayConfiguration(&mut change))?;
            if let Err(err) = succeeded(CGConfigureDisplayWithDisplayMode(
                change,
                id,
                Some(to),
                None,
            )) {
                CGCancelDisplayConfiguration(change);
                return Err(err);
            }
            succeeded(CGCompleteDisplayConfiguration(
                change,
                CGConfigureOption::ForAppOnly,
            ))
        }
    }
}

fn succeeded(error: CGError) -> Result<(), String> {
    if error == CGError::Success {
        Ok(())
    } else {
        Err(format!("Core Graphics says {}", error.0))
    }
}

/// `mode` as Plays compares it.
fn mode(mode: &CGDisplayMode) -> Mode {
    Mode {
        id: u64::from(CGDisplayMode::io_display_mode_id(Some(mode)).cast_unsigned()),
        rate: CGDisplayMode::refresh_rate(Some(mode)),
    }
}

/// The modes of screen `id` that show the same as `now`, and differ only in
/// their rate, with `now` itself.
fn alike(id: u32, now: &CGDisplayMode) -> Option<Vec<CFRetained<CGDisplayMode>>> {
    // Without this, macOS leaves out the modes of a scaled screen.
    // SAFETY: the key is a constant of Core Graphics.
    let key = unsafe { kCGDisplayShowDuplicateLowResolutionModes };
    let options = CFDictionary::from_slices(&[key], &[CFBoolean::new(true)]);
    // SAFETY: the options have the key and the type that Core Graphics names.
    let all = unsafe { CGDisplayCopyAllDisplayModes(id, Some(options.as_opaque())) }?;
    // SAFETY: Core Graphics fills the list with modes.
    let all = unsafe { all.cast_unchecked::<CGDisplayMode>() };
    let picture = |mode: &CGDisplayMode| {
        let mode = Some(mode);
        (
            CGDisplayMode::width(mode),
            CGDisplayMode::height(mode),
            CGDisplayMode::pixel_width(mode),
            CGDisplayMode::pixel_height(mode),
            CGDisplayMode::io_flags(mode) & !NOT_THE_PICTURE,
        )
    };
    let wanted = picture(now);
    Some(all.iter().filter(|mode| picture(mode) == wanted).collect())
}

#[cfg(test)]
#[path = "tests/mod+macos.rs"]
mod tests;
