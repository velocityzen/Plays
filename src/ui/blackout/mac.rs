//! The covers on macOS: borderless black windows over each screen's whole
//! frame, above the menu bar and Dock, on every Space, which never become
//! key. AppKit on the main thread, where gpui runs the app.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior,
    NSWindowLevel, NSWindowStyleMask,
};
use objc2_foundation::NSRect;

use super::{Mouse, Screen, Spot};
use crate::ui::displays::os::{contains, number};

/// Above the menu bar (24) and the Dock (20): `NSStatusWindowLevel`.
const LEVEL: NSWindowLevel = 25;

#[derive(Default)]
pub struct Covers {
    windows: Vec<Retained<NSWindow>>,
}

impl Covers {
    /// The display with the mouse, where on the desktop it is, and whether
    /// a button is down.
    pub fn mouse(&mut self, _: &[Screen], _: f32) -> Option<Mouse> {
        let mtm = MainThreadMarker::new()?;
        let at = NSEvent::mouseLocation();
        let buttons = NSEvent::pressedMouseButtons();
        let display = screens(mtm)
            .into_iter()
            .find_map(|(id, frame)| contains(frame, at).then_some(id))?;
        Some(Mouse {
            spot: Spot { display, at: None },
            at: (at.x, at.y),
            busy: buttons != 0,
        })
    }

    /// Nothing is full screen: macOS says where the mouse is when asked.
    pub fn forget(&mut self) {}

    /// Cover `covers`, and nothing else.
    pub fn show(&mut self, covers: &[Screen], _: f32) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        for window in self.windows.drain(..) {
            window.orderOut(None);
            window.close();
        }
        // On every Space, staying put when they change, left out of ⌘` and
        // allowed beside a window full screen in its own Space.
        let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenAuxiliary;
        let screens = screens(mtm);
        for cover in covers {
            let Some(&(_, frame)) = screens.iter().find(|(id, _)| *id == cover.display) else {
                continue;
            };
            // SAFETY: made on the main thread, and kept by `Covers` rather
            // than released by AppKit as it closes.
            let window = unsafe {
                let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                    mtm.alloc(),
                    frame,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                );
                window.setReleasedWhenClosed(false);
                window
            };
            window.setBackgroundColor(Some(&NSColor::blackColor()));
            window.setOpaque(true);
            window.setHasShadow(false);
            window.setLevel(LEVEL);
            window.setCollectionBehavior(behavior);
            window.setFrame_display(frame, true);
            window.orderFrontRegardless();
            self.windows.push(window);
        }
    }
}

/// Each screen's `CGDirectDisplayID` and frame, in AppKit's global terms.
fn screens(mtm: MainThreadMarker) -> Vec<(u32, NSRect)> {
    NSScreen::screens(mtm)
        .iter()
        .filter_map(|screen| Some((number(&screen)?, screen.frame())))
        .collect()
}
