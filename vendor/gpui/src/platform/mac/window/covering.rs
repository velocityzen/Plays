//! Plays: a window full screen over its display, in the Space it is in,
//! and back as it was (`FullscreenStyle::OverDisplay`, see PLAYS.md).

use cocoa::{
    appkit::{NSApplication, NSScreen, NSWindow, NSWindowButton, NSWindowStyleMask},
    base::{id, nil},
    foundation::{NSArray, NSPoint, NSRect, NSSize, NSUInteger},
};
use objc::{
    msg_send,
    runtime::{BOOL, NO, YES},
    sel, sel_impl,
};
use parking_lot::Mutex;
use std::sync::Arc;

use super::{MacWindowState, NSFloatingWindowLevel, NSNormalWindowLevel};

/// A window covering its display, full screen in the Space it is
/// in, and what it was before.
pub(super) struct Covering {
    frame: NSRect,
    style: NSWindowStyleMask,
    has_shadow: BOOL,
    movable: BOOL,
    /// The app's presentation options before, which come back whenever the
    /// window isn't key.
    pub(super) presentation: NSUInteger,
}

/// The menu bar and Dock out of the way of a window covering its
/// display, there again when the mouse goes to them: auto-hide each.
pub(super) const COVERING_PRESENTATION: NSUInteger = (1 << 0) | (1 << 2);

/// Cover the window's display with it, or put it back as it was.
/// Outside any lock: AppKit calls back into the window as its frame changes.
pub(super) unsafe fn toggle_covering(state: &Arc<Mutex<MacWindowState>>) {
    unsafe {
        let mut lock = state.lock();
        let window = lock.native_window;
        let app = NSApplication::sharedApplication(nil);
        if let Some(was) = lock.covering.take() {
            let on_top = lock.on_top;
            drop(lock);
            let _: () = msg_send![app, setPresentationOptions: was.presentation];
            window.setStyleMask_(was.style);
            let _: () = msg_send![window, setHasShadow: was.has_shadow];
            let _: () = msg_send![window, setMovable: was.movable];
            show_window_buttons(window, true);
            window.setFrame_display_(on_a_screen(was.frame, window), YES);
            if on_top {
                window.setLevel_(NSFloatingWindowLevel);
            }
            return;
        }
        let screen = window.screen();
        if screen == nil {
            return;
        }
        let style = window.styleMask();
        lock.fullscreen_restore_bounds = lock.bounds();
        lock.covering = Some(Covering {
            frame: NSWindow::frame(window),
            style,
            has_shadow: msg_send![window, hasShadow],
            movable: msg_send![window, isMovable],
            presentation: msg_send![app, presentationOptions],
        });
        drop(lock);
        window.setLevel_(NSNormalWindowLevel);
        if window.isKeyWindow() == YES {
            let _: () = msg_send![app, setPresentationOptions: COVERING_PRESENTATION];
        }
        window.setStyleMask_(style & !NSWindowStyleMask::NSResizableWindowMask);
        let _: () = msg_send![window, setHasShadow: NO];
        let _: () = msg_send![window, setMovable: NO];
        show_window_buttons(window, false);
        window.setFrame_display_(NSScreen::frame(screen), YES);
    }
}

/// `frame` if any of it is on a screen; or else, as its screen has
/// gone, centered on `window`'s screen, as much of it as fits.
unsafe fn on_a_screen(frame: NSRect, window: id) -> NSRect {
    unsafe {
        let screens = NSScreen::screens(nil);
        let screens: Vec<NSRect> = (0..NSArray::count(screens))
            .map(|i| NSScreen::frame(screens.objectAtIndex(i)))
            .collect();
        let screen = window.screen();
        let area = (screen != nil).then(|| NSScreen::visibleFrame(screen));
        on_screens(frame, &screens, area)
    }
}

/// `frame` if any of it is on one of `screens`; or else, as its screen
/// has gone, centered in `area`, where windows go on the window's screen,
/// as much of it as fits. With the window on no screen, `frame` as it is.
fn on_screens(frame: NSRect, screens: &[NSRect], area: Option<NSRect>) -> NSRect {
    let overlaps = |screen: &NSRect| {
        frame.origin.x < screen.origin.x + screen.size.width
            && screen.origin.x < frame.origin.x + frame.size.width
            && frame.origin.y < screen.origin.y + screen.size.height
            && screen.origin.y < frame.origin.y + frame.size.height
    };
    if screens.iter().any(overlaps) {
        return frame;
    }
    let Some(area) = area else {
        return frame;
    };
    let (width, height) = (
        frame.size.width.min(area.size.width),
        frame.size.height.min(area.size.height),
    );
    NSRect::new(
        NSPoint::new(
            area.origin.x + (area.size.width - width) / 2.,
            area.origin.y + (area.size.height - height) / 2.,
        ),
        NSSize::new(width, height),
    )
}

/// Show or hide the traffic lights.
unsafe fn show_window_buttons(window: id, show: bool) {
    for kind in [
        NSWindowButton::NSWindowCloseButton,
        NSWindowButton::NSWindowMiniaturizeButton,
        NSWindowButton::NSWindowZoomButton,
    ] {
        unsafe {
            let button = window.standardWindowButton_(kind);
            if button != nil {
                let _: () = msg_send![button, setHidden: if show { NO } else { YES }];
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/covering.rs"]
mod tests;
