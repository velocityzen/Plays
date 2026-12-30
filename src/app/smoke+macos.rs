//! What a smoke run asks macOS directly.
//!
//! This covers the open and save dialogs, the Help menu, and the menu of the
//! Dock. It also covers keys in a native text field, and drags on the edge of
//! a window.

use gpui::Window;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, class, msg_send};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSCursor, NSEvent, NSEventModifierFlags, NSEventType,
    NSMenu, NSNormalWindowLevel, NSResponder, NSScreen, NSWindow, NSWindowNumberListOptions,
    NSWindowStyleMask,
};
use objc2_core_graphics::CGWarpMouseCursorPosition;
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};

use ui::appkit::ns_window;

/// The open or save dialog up, if one is.
fn dialog() -> Option<Retained<NSWindow>> {
    let mtm = MainThreadMarker::new()?;
    NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|window| window.isKindOfClass(class!(NSSavePanel)) && window.isVisible())
}

/// Returns `true` if an open or save dialog is visible.
pub fn dialog_up() -> bool {
    dialog().is_some()
}

/// Returns `true` if an open or save dialog is in front of all other windows
/// of the app, at the expected level.
///
/// With `floating`, the dialog must be above the windows of other apps.
/// Without it, the dialog must be at the normal level.
pub fn dialog_in_front(floating: bool) -> bool {
    let Some((mtm, dialog)) = MainThreadMarker::new().zip(dialog()) else {
        return false;
    };
    // The app's windows on screen, front to back: its own, the menu bar
    // left out, which macOS lists as the app's too, the window server's,
    // in front of them all.
    let app = NSApplication::sharedApplication(mtm);
    let front = NSWindow::windowNumbersWithOptions(NSWindowNumberListOptions(0), mtm)
        .into_iter()
        .flatten()
        .map(|number| number.integerValue())
        .find(|&number| app.windowWithWindowNumber(number).is_some());
    let in_front = front == Some(dialog.windowNumber());
    in_front && (dialog.level() > NSNormalWindowLevel) == floating
}

/// Returns the title of the menu to which macOS adds its search field, or
/// `None` if the app did not set one.
pub fn help_menu() -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let menu = NSApplication::sharedApplication(mtm).helpMenu()?;
    Some(menu.title().to_string())
}

/// The menu that the app gives to the Dock. macOS adds its own items to it.
pub struct DockMenu(Retained<NSMenu>);

impl DockMenu {
    /// Asks the app for its Dock menu, as the Dock does. Returns `None` if the
    /// app has none.
    pub fn request() -> Option<Self> {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let delegate = app.delegate()?;
        // SAFETY: the app's delegate answers it, with a menu or none, on the
        // main thread.
        let menu: Option<Retained<NSMenu>> =
            unsafe { msg_send![&*delegate, applicationDockMenu: &*app] };
        menu.map(Self)
    }

    /// Returns the title of the item at `index`, counted from 0, or `None` if
    /// there is no such item.
    pub fn title(&self, index: isize) -> Option<String> {
        Some(self.0.itemAtIndex(index)?.title().to_string())
    }

    /// Returns the title of each item and whether it is enabled.
    ///
    /// Do not call this during an update of the app, because macOS asks the
    /// app for the state of each item.
    pub fn listed(&self) -> Vec<(String, bool)> {
        self.0.update();
        (self.0.itemArray().iter())
            .map(|item| (item.title().to_string(), item.isEnabled()))
            .collect()
    }

    /// Runs the item at `index`, counted from 0. Do not call this during an
    /// update of the app.
    pub fn pick(&self, index: isize) {
        self.0.performActionForItemAtIndex(index);
    }
}

/// Closes the open or save dialog, like its Cancel button.
pub fn cancel_dialog() {
    if let Some(dialog) = dialog() {
        // SAFETY: a save panel, and an open panel, answers `cancel:`, on the
        // main thread.
        let () = unsafe { msg_send![&*dialog, cancel: None::<&AnyObject>] };
    }
}

/// Drags the mouse on `window`.
///
/// `from` is the start position as a fraction of the window size, from the
/// bottom left corner, with values from 0 to 1. `by` is the distance in
/// points. The app receives mouse events, but the pointer on the screen does
/// not move.
pub fn drag(window: &Window, from: (f64, f64), by: (f64, f64)) {
    /// The number of mouse events between the press and the release.
    const MOVES: u32 = 12;
    let Some((mtm, window)) = MainThreadMarker::new().zip(ns_window(window)) else {
        return;
    };
    let frame = window.frame().size;
    // A point inside, where its side is taken hold of.
    let along = |at: f64, long: f64| (at * long).clamp(1., long - 1.);
    let (x, y) = (along(from.0, frame.width), along(from.1, frame.height));
    let send = |kind: NSEventType, moves: u32| {
        let part = f64::from(moves) / f64::from(MOVES);
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            NSPoint::new(x + by.0 * part, y + by.1 * part),
            NSEventModifierFlags::empty(),
            0.,
            window.windowNumber(),
            None,
            0,
            1,
            1.,
        );
        if let Some(event) = event {
            NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
        }
    };
    send(NSEventType::LeftMouseDown, 0);
    for moves in 1..=MOVES {
        send(NSEventType::LeftMouseDragged, moves);
    }
    send(NSEventType::LeftMouseUp, MOVES);
}

/// Returns `true` if the pointer of the app is an empty picture, which macOS
/// draws as nothing.
pub fn pointer_hidden() -> bool {
    let size = NSCursor::currentCursor().image().size();
    (size.width, size.height) == (1., 1.)
}

/// Puts the pointer on the screen back where it was when dropped.
pub struct PointerPutBack(NSPoint);

impl PointerPutBack {
    /// Keeps the current position of the pointer.
    pub fn new() -> Self {
        Self(NSEvent::mouseLocation())
    }
}

impl Drop for PointerPutBack {
    fn drop(&mut self) {
        put_pointer(self.0);
    }
}

/// Puts the pointer at `at`, in AppKit's terms: from the bottom left corner
/// of the first screen, where the call counts from its top left corner.
fn put_pointer(at: NSPoint) {
    let screens = MainThreadMarker::new().map(NSScreen::screens);
    if let Some(first) = screens.and_then(|screens| screens.firstObject()) {
        let top = first.frame().size.height;
        CGWarpMouseCursorPosition(NSPoint::new(at.x, top - at.y));
    }
}

/// Moves the pointer on the screen to the middle of `window`, and tells the
/// window.
pub fn rest_pointer(window: &Window) {
    if let Some(native) = ns_window(window) {
        let frame = native.frame();
        put_pointer(NSPoint::new(
            frame.origin.x + frame.size.width / 2.,
            frame.origin.y + frame.size.height / 2.,
        ));
        nudge_pointer(window);
    }
}

/// Sends a move of the mouse to `window`. The pointer on the screen does not
/// move.
pub fn nudge_pointer(window: &Window) {
    send_mouse(window, &[(NSEventType::MouseMoved, 0)]);
}

/// Sends a double click to `window`, at the position of the pointer.
pub fn double_click(window: &Window) {
    send_mouse(
        window,
        &[
            (NSEventType::LeftMouseDown, 1),
            (NSEventType::LeftMouseUp, 1),
            (NSEventType::LeftMouseDown, 2),
            (NSEventType::LeftMouseUp, 2),
        ],
    );
}

/// Sends mouse events to `window`, at the position of the pointer: the kind
/// of each, and which click in a row it is.
fn send_mouse(window: &Window, events: &[(NSEventType, isize)]) {
    let Some((mtm, window)) = MainThreadMarker::new().zip(ns_window(window)) else {
        return;
    };
    for &(kind, clicks) in events {
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            window.mouseLocationOutsideOfEventStream(),
            NSEventModifierFlags::empty(),
            0.,
            window.windowNumber(),
            None,
            0,
            clicks,
            1.,
        );
        if let Some(event) = event {
            NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
        }
    }
}

/// A native window of macOS with a focused text field.
///
/// It tests the keys that Plays provides for native text fields, such as the
/// search field of the Help menu.
pub struct TextField {
    window: Retained<NSWindow>,
}

impl TextField {
    /// Opens a window whose text field contains `text`, with the cursor at the
    /// end.
    ///
    /// Returns `None` outside the main thread, or if the field cannot get the
    /// focus.
    pub fn open(text: &str) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let at = |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        // SAFETY: made on the main thread, and kept by this rather than
        // released by AppKit as it closes.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                at(200., 200., 300., 60.),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        let content = window.contentView()?;
        // SAFETY: an NSTextField, made, framed and put in the window on the
        // main thread, then typed in.
        unsafe {
            let field: Retained<AnyObject> = msg_send![
                class!(NSTextField),
                textFieldWithString: &*NSString::from_str(text)
            ];
            let () = msg_send![&*field, setFrame: at(10., 15., 280., 24.)];
            let () = msg_send![&*content, addSubview: &*field];
            let typed: bool = msg_send![&*window, makeFirstResponder: &*field];
            typed.then_some(())?;
        }
        window.orderFrontRegardless();
        let field = Self { window };
        let end = text.encode_utf16().count();
        let editor = field.editor()?;
        // SAFETY: the field's editor, an NSTextView, on the main thread.
        let () = unsafe { msg_send![&*editor, setSelectedRange: NSRange::new(end, 0)] };
        Some(field)
    }

    /// The text view the field is typed in with, as it has the keys.
    fn editor(&self) -> Option<Retained<NSResponder>> {
        let responder = self.window.firstResponder()?;
        responder
            .isKindOfClass(class!(NSTextView))
            .then_some(responder)
    }

    /// Returns the start and the length of the selection, in UTF-16 units.
    pub fn selected(&self) -> Option<(usize, usize)> {
        let editor = self.editor()?;
        // SAFETY: an NSTextView's selection, on the main thread.
        let range: NSRange = unsafe { msg_send![&*editor, selectedRange] };
        Some((range.location, range.length))
    }

    /// Sends a press and a release of `key` with `modifiers` to the window.
    pub fn press(&self, key: &str, modifiers: NSEventModifierFlags) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let key = NSString::from_str(key);
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0., 0.),
                modifiers,
                0.,
                self.window.windowNumber(),
                None,
                &key,
                &key,
                false,
                0,
            );
            if let Some(event) = event {
                NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
            }
        }
    }

    /// Closes the window.
    pub fn close(self) {
        self.window.close();
    }
}
