//! Plays: the pointer hidden until the mouse moves (see PLAYS.md). macOS
//! has `setHiddenUntilMouseMoves:` for that, but shows the pointer again at
//! each press and release too, with the mouse where it was. So the pointer
//! is made an empty one as well, and a click has nothing to show. AppKit
//! makes it an arrow as a window changes under it, so the app makes it empty
//! again after each event, and as AppKit asks a window's view what it is.

use block::ConcreteBlock;
use cocoa::{
    appkit::NSEventMask,
    base::{NO, YES, id, nil},
    foundation::{NSInteger, NSPoint, NSSize},
};
use objc::{class, msg_send, rc::StrongPtr, sel, sel_impl};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use super::ns_string;

/// The pointer, hidden or not.
#[derive(Default)]
pub(super) struct HiddenCursor(Rc<RefCell<Option<Hidden>>>);

impl HiddenCursor {
    /// Hide the pointer until the mouse moves, wherever it goes, or a
    /// window of the app is no longer the one with the keys.
    ///
    /// # Safety
    ///
    /// On the main thread.
    pub(super) unsafe fn hide(&self) {
        let mut hidden = self.0.borrow_mut();
        let hidden = hidden.get_or_insert_with(|| unsafe { Hidden::new(&self.0) });
        unsafe {
            // Hides what macOS makes the pointer on its own, too.
            let _: () = msg_send![class!(NSCursor), setHiddenUntilMouseMoves: YES];
            hidden.set();
        }
    }

    /// Hide it again if it is hidden and something set another since:
    /// whether it is hidden.
    ///
    /// # Safety
    ///
    /// As `hide`.
    pub(super) unsafe fn keep(&self) -> bool {
        let hidden = self.0.borrow();
        if let Some(hidden) = &*hidden {
            unsafe { hidden.set() };
        }
        hidden.is_some()
    }

    /// The pointer is an arrow again, if it was hidden.
    pub(super) fn show(&self) {
        show(&self.0);
    }
}

fn show(cursor: &RefCell<Option<Hidden>>) {
    // Let go of outside the borrow, as AppKit is called for it.
    let hidden = cursor.borrow_mut().take();
    drop(hidden);
}

/// The empty pointer, and what waits to show another in its place. Shown
/// again as it's dropped.
struct Hidden {
    empty: StrongPtr,
    /// The mouse moving: over the app's windows, and over all else.
    moves: Vec<StrongPtr>,
    /// A window losing the keys, as it closes too.
    resigned: StrongPtr,
}

impl Hidden {
    unsafe fn new(cursor: &Rc<RefCell<Option<Self>>>) -> Self {
        let moved = NSEventMask::NSMouseMovedMask
            | NSEventMask::NSLeftMouseDraggedMask
            | NSEventMask::NSRightMouseDraggedMask
            | NSEventMask::NSOtherMouseDraggedMask;
        let shows = |cursor: &Rc<RefCell<Option<Self>>>| {
            let cursor: Weak<_> = Rc::downgrade(cursor);
            move || {
                if let Some(cursor) = cursor.upgrade() {
                    show(&cursor);
                }
            }
        };
        unsafe {
            // The app's own events go on to its windows.
            let shown = shows(cursor);
            let own = ConcreteBlock::new(move |event: id| -> id {
                shown();
                event
            })
            .copy();
            let shown = shows(cursor);
            let others = ConcreteBlock::new(move |_: id| shown()).copy();
            let shown = shows(cursor);
            let resigned = ConcreteBlock::new(move |_: id| shown()).copy();

            let own: id = msg_send![class!(NSEvent),
                addLocalMonitorForEventsMatchingMask: moved.bits()
                handler: &*own];
            let others: id = msg_send![class!(NSEvent),
                addGlobalMonitorForEventsMatchingMask: moved.bits()
                handler: &*others];
            let center: id = msg_send![class!(NSNotificationCenter), defaultCenter];
            let resigned: id = msg_send![center,
                addObserverForName: ns_string("NSWindowDidResignKeyNotification")
                object: nil
                queue: nil
                usingBlock: &*resigned];
            Self {
                empty: empty_cursor(),
                moves: [own, others]
                    .into_iter()
                    .filter(|monitor| !monitor.is_null())
                    .map(|monitor| StrongPtr::retain(monitor))
                    .collect(),
                resigned: StrongPtr::retain(resigned),
            }
        }
    }

    /// Make the app's pointer the empty one, where it isn't: AppKit can set
    /// another.
    unsafe fn set(&self) {
        if !self.is_current() {
            unsafe {
                let _: () = msg_send![*self.empty, set];
            }
        }
    }

    /// Whether the app's pointer is the empty one.
    fn is_current(&self) -> bool {
        // SAFETY: made on the main thread, and never leaves it.
        let current: id = unsafe { msg_send![class!(NSCursor), currentCursor] };
        current == *self.empty
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        // SAFETY: made on the main thread, and never leaves it. What's
        // removed is let go of only later, as one of them may be running.
        unsafe {
            for monitor in self.moves.drain(..) {
                let _: () = msg_send![class!(NSEvent), removeMonitor: *monitor];
                monitor.autorelease();
            }
            let center: id = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center, removeObserver: *self.resigned];
            self.resigned.clone().autorelease();
            if self.is_current() {
                let arrow: id = msg_send![class!(NSCursor), arrowCursor];
                let _: () = msg_send![arrow, set];
            }
        }
    }
}

/// A pointer with nothing in it: one pixel, all of it see-through.
unsafe fn empty_cursor() -> StrongPtr {
    unsafe {
        let planes: *mut *mut u8 = std::ptr::null_mut();
        let bitmap: id = msg_send![class!(NSBitmapImageRep), alloc];
        let bitmap = StrongPtr::new(msg_send![bitmap,
            initWithBitmapDataPlanes: planes
            pixelsWide: 1 as NSInteger
            pixelsHigh: 1 as NSInteger
            bitsPerSample: 8 as NSInteger
            samplesPerPixel: 4 as NSInteger
            hasAlpha: YES
            isPlanar: NO
            colorSpaceName: ns_string("NSDeviceRGBColorSpace")
            bytesPerRow: 4 as NSInteger
            bitsPerPixel: 32 as NSInteger
        ]);
        let pixel: *mut u8 = msg_send![*bitmap, bitmapData];
        if !pixel.is_null() {
            pixel.write_bytes(0, 4);
        }
        let image: id = msg_send![class!(NSImage), alloc];
        let image = StrongPtr::new(msg_send![image, initWithSize: NSSize::new(1., 1.)]);
        let _: () = msg_send![*image, addRepresentation: *bitmap];
        let cursor: id = msg_send![class!(NSCursor), alloc];
        StrongPtr::new(msg_send![cursor, initWithImage: *image hotSpot: NSPoint::new(0., 0.)])
    }
}

#[cfg(test)]
#[path = "tests/hidden_cursor.rs"]
mod tests;
