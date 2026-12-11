//! Mouse and key events posted as the HID system's, as a person's are, each
//! logged with the host time it was posted at: the clock ScreenCaptureKit
//! times the window's pictures by.

use std::thread;
use std::time::Duration;

use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton,
};
use objc2_core_media::CMClock;

use crate::metrics::{Posted, Step};

/// Now, in seconds, on the host clock.
pub fn now() -> f64 {
    // SAFETY: the host time clock is the system's, always there; reading
    // it is a plain call.
    unsafe { CMClock::host_time_clock().time().seconds() }
}

/// Wait `seconds`.
pub fn wait(seconds: f64) {
    thread::sleep(Duration::from_secs_f64(seconds));
}

/// Events posted, and what each did.
pub struct Input {
    source: CFRetained<CGEventSource>,
    pub posted: Vec<Posted>,
}

/// What a mouse event does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouse {
    Move,
    Down,
    Drag,
    Up,
}

impl Input {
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

    /// The mouse at `at`, in the screen's points from its top left, doing
    /// `what`.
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

    /// The key `code` pressed (or let go of), repeating as held where
    /// `repeat` says.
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

    /// The key `code` pressed and let go of.
    pub fn tap(&self, code: u16) {
        self.key(code, true, false);
        wait(0.03);
        self.key(code, false, false);
    }

    /// `step` logged as done now.
    pub fn log(&mut self, step: Step) {
        self.posted.push(Posted { time: now(), step });
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.no_modifiers();
    }
}
