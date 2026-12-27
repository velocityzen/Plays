//! Mouse and key events for the player, sent as if they came from real
//! hardware.
//!
//! A log records what was done and when. The times are on the host clock of
//! macOS, which also gives the times of the captured pictures.

use std::thread;
use std::time::Duration;

use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton,
};
use objc2_core_media::CMClock;

use crate::metrics::{Posted, Step};

/// Returns the current time on the host clock, in seconds.
pub fn now() -> f64 {
    // SAFETY: the host time clock is the system's, always there; reading
    // it is a plain call.
    unsafe { CMClock::host_time_clock().time().seconds() }
}

/// Blocks the current thread for `seconds`.
///
/// # Panics
///
/// Panics if `seconds` is negative, not finite or too large for a
/// [`Duration`].
pub fn wait(seconds: f64) {
    thread::sleep(Duration::from_secs_f64(seconds));
}

/// A source of mouse and key events, with a log of the steps.
///
/// All modifier keys are released when this value is created and when it is
/// dropped.
pub struct Input {
    source: CFRetained<CGEventSource>,
    /// The steps so far, with their times. [`Input::log`] adds them.
    pub posted: Vec<Posted>,
}

/// An action of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouse {
    /// A move without a pressed button.
    Move,
    /// A press of the left button.
    Down,
    /// A move with the left button pressed.
    Drag,
    /// A release of the left button.
    Up,
}

impl Input {
    /// Creates the event source and releases all modifier keys.
    ///
    /// # Errors
    ///
    /// Returns an error if macOS gives no event source.
    pub fn new() -> Result<Self, String> {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .ok_or("no event source to post events from")?;
        let input = Self {
            source,
            posted: Vec::new(),
        };
        input.no_modifiers();
        Ok(input)
    }

    /// No modifier key held. Each event posted carries the modifiers the
    /// system has as held, and those an arrow key's event is made with,
    /// the function key's among them, stay held once posted: a key after
    /// it would be taken for that key with fn.
    fn no_modifiers(&self) {
        if let Some(event) = CGEvent::new(Some(&self.source)) {
            CGEvent::set_type(Some(&event), CGEventType::FlagsChanged);
            self.post(&event);
        }
    }

    /// `event` posted as the HID system's, holding no modifier.
    fn post(&self, event: &CGEvent) {
        CGEvent::set_flags(Some(event), CGEventFlags(0));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
    }

    /// Sends the mouse action `what` at the position `at`, in points from the
    /// top left corner of the main display.
    pub fn mouse(&self, what: Mouse, at: (f64, f64)) {
        let kind = match what {
            Mouse::Move => CGEventType::MouseMoved,
            Mouse::Down => CGEventType::LeftMouseDown,
            Mouse::Drag => CGEventType::LeftMouseDragged,
            Mouse::Up => CGEventType::LeftMouseUp,
        };
        let point = CGPoint::new(at.0, at.1);
        if let Some(event) =
            CGEvent::new_mouse_event(Some(&self.source), kind, point, CGMouseButton::Left)
        {
            self.post(&event);
        }
    }

    /// Sends a key event without modifier keys.
    ///
    /// `code` is the virtual key code of macOS. The key goes down if `down` is
    /// `true`, else it goes up. Set `repeat` for the events that a held key
    /// repeats.
    pub fn key(&self, code: u16, down: bool, repeat: bool) {
        let Some(event) = CGEvent::new_keyboard_event(Some(&self.source), code, down) else {
            return;
        };
        if repeat {
            CGEvent::set_integer_value_field(
                Some(&event),
                CGEventField::KeyboardEventAutorepeat,
                1,
            );
        }
        self.post(&event);
    }

    /// Presses the key `code` and releases it after 30 milliseconds.
    pub fn tap(&self, code: u16) {
        self.key(code, true, false);
        wait(0.03);
        self.key(code, false, false);
    }

    /// Adds `step` to the log with the current time.
    pub fn log(&mut self, step: Step) {
        self.posted.push(Posted { time: now(), step });
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.no_modifiers();
    }
}
