//! What a smoke run asks macOS itself: whether an open or save dialog is
//! up, in front of the app's windows and floating, as the window server
//! has them; and which menu is Help.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, class, msg_send};
use objc2_app_kit::{NSApplication, NSNormalWindowLevel, NSWindow, NSWindowNumberListOptions};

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
    // The app's windows on screen, front to back.
    let front = NSWindow::windowNumbersWithOptions(NSWindowNumberListOptions(0), mtm)
        .and_then(|numbers| numbers.firstObject());
    let in_front = front.is_some_and(|number| number.integerValue() == dialog.windowNumber());
    in_front && (dialog.level() > NSNormalWindowLevel) == floating
}

/// The title of the menu macOS puts its own search in, of the menus'
/// items, if it was told one.
pub fn help_menu() -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let menu = NSApplication::sharedApplication(mtm).helpMenu()?;
    Some(menu.title().to_string())
}

/// Close the open or save dialog, as its Cancel button does.
pub fn cancel_dialog() {
    if let Some(dialog) = dialog() {
        // SAFETY: a save panel, and an open panel, answers `cancel:`, on the
        // main thread.
        let () = unsafe { msg_send![&*dialog, cancel: None::<&AnyObject>] };
    }
}
