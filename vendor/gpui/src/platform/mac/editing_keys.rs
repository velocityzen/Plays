//! Plays: ⌘A, ⌘C, ⌘V and ⌘X in macOS's own text fields in the app, as the
//! Help menu's search: select all, copy, paste and cut. A text field has
//! those keys from an Edit menu, which Plays hasn't; and while a menu is
//! open, a key goes straight to its field, which takes them for nothing, no
//! menu's keys looked at. So the app does them in the text view that has
//! the keys itself, as it takes each off the queue (`GPUIApplication`'s
//! `nextEventMatchingMask:untilDate:inMode:dequeue:`). Plays' own windows
//! take their keys themselves, and are left alone.

use std::ffi::CStr;

use cocoa::{
    appkit::{NSEvent, NSEventModifierFlags, NSEventType},
    base::{id, nil},
    foundation::NSString,
};
use objc::{class, msg_send, runtime::BOOL, runtime::NO, sel, sel_impl};

/// What an editing key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Editing {
    SelectAll,
    Copy,
    Paste,
    Cut,
}

impl Editing {
    /// What `characters`, typed with `modifiers` held, do: ⌘ and A, C, V or
    /// X, whatever Caps Lock does; nothing with another modifier held too.
    pub(crate) fn of(characters: &str, modifiers: NSEventModifierFlags) -> Option<Self> {
        let held = modifiers
            & (NSEventModifierFlags::NSCommandKeyMask
                | NSEventModifierFlags::NSShiftKeyMask
                | NSEventModifierFlags::NSAlternateKeyMask
                | NSEventModifierFlags::NSControlKeyMask);
        if held != NSEventModifierFlags::NSCommandKeyMask {
            return None;
        }
        match characters.to_lowercase().as_str() {
            "a" => Some(Self::SelectAll),
            "c" => Some(Self::Copy),
            "v" => Some(Self::Paste),
            "x" => Some(Self::Cut),
            _ => None,
        }
    }
}

/// Do `event` as an editing key in `responder`, the view that has the keys,
/// where it's a key pressed and that's a text view: whether it was done, so
/// the event is spent.
pub(crate) unsafe fn done(event: id, responder: impl FnOnce() -> id) -> bool {
    unsafe {
        if event.is_null() || event.eventType() != NSEventType::NSKeyDown {
            return false;
        }
        let characters = event.characters();
        if characters.is_null() {
            return false;
        }
        let characters = CStr::from_ptr(characters.UTF8String()).to_string_lossy();
        let Some(editing) = Editing::of(&characters, event.modifierFlags()) else {
            return false;
        };
        let responder = responder();
        if responder.is_null() {
            return false;
        }
        let text: BOOL = msg_send![responder, isKindOfClass: class!(NSTextView)];
        if text == NO {
            return false;
        }
        let () = match editing {
            Editing::SelectAll => msg_send![responder, selectAll: nil],
            Editing::Copy => msg_send![responder, copy: nil],
            Editing::Paste => msg_send![responder, paste: nil],
            Editing::Cut => msg_send![responder, cut: nil],
        };
        true
    }
}

/// The view that has the keys in the window `event` was typed in: the text
/// view of one of macOS's fields being typed in, as the Help menu's search,
/// a Plays window's own view, or nil without a window.
pub(crate) unsafe fn responder(event: id) -> id {
    unsafe {
        let window: id = msg_send![event, window];
        if window.is_null() {
            return nil;
        }
        msg_send![window, firstResponder]
    }
}

#[cfg(test)]
#[path = "tests/editing_keys.rs"]
mod tests;
