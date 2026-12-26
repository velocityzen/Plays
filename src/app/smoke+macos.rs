//! What a smoke run asks macOS itself: whether an open or save dialog is
//! up, in front of the app's windows and floating, as the window server
//! has them; which menu is Help; the Dock's menu; what keys do in a text
//! field of its own; and a window's sides dragged.

use gpui::Window;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, class, msg_send};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEvent, NSEventModifierFlags, NSEventType, NSMenu,
    NSNormalWindowLevel, NSResponder, NSWindow, NSWindowNumberListOptions, NSWindowStyleMask,
};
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

/// Whether an open or save dialog is up.
pub fn dialog_up() -> bool {
    dialog().is_some()
}

/// Whether an open or save dialog is up in front of the app's other
/// windows, and, with `floating`, above other apps' windows.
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

/// The title of the menu macOS puts its own search in, of the menus'
/// items, if it was told one.
pub fn help_menu() -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let menu = NSApplication::sharedApplication(mtm).helpMenu()?;
    Some(menu.title().to_string())
}

/// The menu the app gives the Dock as it opens it, which macOS adds its own
/// rows to.
pub struct DockMenu(Retained<NSMenu>);

impl DockMenu {
    /// It, asked for as the Dock's opened; none where the app gives none.
    pub fn asked() -> Option<Self> {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let delegate = app.delegate()?;
        // SAFETY: the app's delegate answers it, with a menu or none, on the
        // main thread.
        let menu: Option<Retained<NSMenu>> =
            unsafe { msg_send![&*delegate, applicationDockMenu: &*app] };
        menu.map(Self)
    }

    /// The title of the item at `index`, from 0, if it has one there.
    pub fn title(&self, index: isize) -> Option<String> {
        Some(self.0.itemAtIndex(index)?.title().to_string())
    }

    /// Each item's title, and whether it can be picked, as macOS asks the
    /// app. Not in an update of the app, which is asked in one.
    pub fn listed(&self) -> Vec<(String, bool)> {
        self.0.update();
        (self.0.itemArray().iter())
            .map(|item| (item.title().to_string(), item.isEnabled()))
            .collect()
    }

    /// Pick the item at `index`, from 0. Not in an update of the app.
    pub fn pick(&self, index: isize) {
        self.0.performActionForItemAtIndex(index);
    }
}

/// Close the open or save dialog, as its Cancel button does.
pub fn cancel_dialog() {
    if let Some(dialog) = dialog() {
        // SAFETY: a save panel, and an open panel, answers `cancel:`, on the
        // main thread.
        let () = unsafe { msg_send![&*dialog, cancel: None::<&AnyObject>] };
    }
}

/// Press the mouse on `window` at `from`, from 0 to 1 across and up it, drag
/// it `by` points, and let go: as events the app gets, not the pointer.
pub fn drag(window: &Window, from: (f64, f64), by: (f64, f64)) {
    /// How many moves it takes.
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

/// A window of macOS's own, its text field being typed in, as the Help
/// menu's search is: the keys Plays gives macOS's text fields, tried there.
pub struct TextField {
    window: Retained<NSWindow>,
}

impl TextField {
    /// One holding `text`, the cursor at its end; none off the main thread.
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

    /// Where its selection starts, and how long it is, in UTF-16 units.
    pub fn selected(&self) -> Option<(usize, usize)> {
        let editor = self.editor()?;
        // SAFETY: an NSTextView's selection, on the main thread.
        let range: NSRange = unsafe { msg_send![&*editor, selectedRange] };
        Some((range.location, range.length))
    }

    /// Press `key` with `modifiers` held, and let go, as typed in it.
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

    pub fn close(self) {
        self.window.close();
    }
}
