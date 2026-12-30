use super::*;
use crate::platform::mac::alone::alone;

/// The app's pointer, and whether anything of it shows.
unsafe fn pointer() -> (id, bool) {
    unsafe {
        let cursor: id = msg_send![class!(NSCursor), currentCursor];
        let image: id = msg_send![cursor, image];
        let drawn: id = msg_send![image, representations];
        let bitmap: id = msg_send![drawn, firstObject];
        let is_bitmap: cocoa::base::BOOL =
            msg_send![bitmap, isKindOfClass: class!(NSBitmapImageRep)];
        if is_bitmap == NO {
            return (cursor, true);
        }
        let pixel: *const u8 = msg_send![bitmap, bitmapData];
        let size: NSSize = msg_send![image, size];
        let empty = (size.width, size.height) == (1., 1.) && *pixel.add(3) == 0;
        (cursor, !empty)
    }
}

unsafe fn arrow() -> id {
    unsafe { msg_send![class!(NSCursor), arrowCursor] }
}

/// The app: AppKit has no arrow without one.
unsafe fn app() -> id {
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// Hidden, the pointer is an empty one, so that macOS has nothing to show
/// at a click; and an arrow once it's shown.
#[test]
fn a_hidden_pointer_is_an_empty_one_till_its_shown() {
    if !alone(
        module_path!(),
        "a_hidden_pointer_is_an_empty_one_till_its_shown",
    ) {
        return;
    }
    let cursor = HiddenCursor::default();
    // SAFETY: a process of its own, with one thread that calls AppKit.
    unsafe {
        app();
        let _: () = msg_send![arrow(), set];
        cursor.show();
        assert_eq!(pointer(), (arrow(), true), "never hidden");

        cursor.hide();
        let (empty, shows) = pointer();
        assert!(!shows, "hidden");
        cursor.hide();
        assert_eq!(pointer(), (empty, false), "hidden at each frame");

        // AppKit sets one of its own, as it does at a window's edges.
        let _: () = msg_send![arrow(), set];
        cursor.hide();
        assert_eq!(pointer(), (empty, false), "hidden again");

        cursor.show();
        assert_eq!(pointer(), (arrow(), true), "shown");
        cursor.hide();
        assert!(!pointer().1, "hidden anew");
        drop(cursor);
        assert_eq!(pointer(), (arrow(), true), "gone");
    }
}

/// Kept hidden, the pointer is the empty one again, whatever AppKit made it
/// meanwhile; and one that's not hidden is left as it is.
#[test]
fn a_hidden_pointer_is_kept_so_and_another_left_alone() {
    if !alone(
        module_path!(),
        "a_hidden_pointer_is_kept_so_and_another_left_alone",
    ) {
        return;
    }
    let cursor = HiddenCursor::default();
    // SAFETY: as above.
    unsafe {
        app();
        let _: () = msg_send![arrow(), set];
        assert!(!cursor.keep(), "never hidden");
        assert_eq!(pointer(), (arrow(), true));

        cursor.hide();
        let _: () = msg_send![arrow(), set];
        assert!(cursor.keep());
        assert!(!pointer().1, "hidden again");

        cursor.show();
        assert!(!cursor.keep(), "shown");
        assert_eq!(pointer(), (arrow(), true));
    }
}

/// Another pointer set meanwhile stays as the hidden one is let go of.
#[test]
fn a_pointer_set_meanwhile_stays() {
    if !alone(module_path!(), "a_pointer_set_meanwhile_stays") {
        return;
    }
    let cursor = HiddenCursor::default();
    // SAFETY: as above.
    unsafe {
        app();
        cursor.hide();
        let hand: id = msg_send![class!(NSCursor), pointingHandCursor];
        let _: () = msg_send![hand, set];
        cursor.show();
        assert_eq!(pointer().0, hand);
    }
}

/// The pointer shows once a window has the keys no more, as it closes or
/// another app comes in front, with no window left to say what it is.
#[test]
fn a_window_that_loses_the_keys_shows_the_pointer() {
    if !alone(
        module_path!(),
        "a_window_that_loses_the_keys_shows_the_pointer",
    ) {
        return;
    }
    let cursor = HiddenCursor::default();
    // SAFETY: as above.
    unsafe {
        app();
        let resigns = || {
            let center: id = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center,
                postNotificationName: ns_string("NSWindowDidResignKeyNotification")
                object: nil];
        };
        for time in ["once", "again"] {
            cursor.hide();
            assert!(!pointer().1, "{time}: hidden");
            resigns();
            assert_eq!(pointer(), (arrow(), true), "{time}: shown");
            assert!(cursor.0.borrow().is_none(), "{time}: nothing waits");
        }
        resigns();
        assert_eq!(pointer(), (arrow(), true));
    }
}

/// The pointer shows as the mouse moves over the app's windows, whether a
/// button is down or not, and stays hidden at a press and a release. The
/// events go on to the window.
#[test]
fn the_mouse_moving_shows_the_pointer_and_a_click_does_not() {
    if !alone(
        module_path!(),
        "the_mouse_moving_shows_the_pointer_and_a_click_does_not",
    ) {
        return;
    }
    use cocoa::appkit::NSEventType::{self, *};
    let cursor = HiddenCursor::default();
    // SAFETY: as above.
    unsafe {
        let app = app();
        let send = |kind: NSEventType| {
            let event: id = msg_send![class!(NSEvent),
                mouseEventWithType: kind
                location: NSPoint::new(5., 5.)
                modifierFlags: 0usize
                timestamp: 0.0f64
                windowNumber: 0 as NSInteger
                context: nil
                eventNumber: 0 as NSInteger
                clickCount: 1 as NSInteger
                pressure: 1.0f32];
            let _: () = msg_send![app, sendEvent: event];
        };
        for kind in [
            NSLeftMouseDown,
            NSLeftMouseUp,
            NSRightMouseDown,
            NSRightMouseUp,
        ] {
            cursor.hide();
            send(kind);
            assert!(!pointer().1, "{}: hidden", kind as u64);
        }
        for kind in [NSMouseMoved, NSLeftMouseDragged, NSRightMouseDragged] {
            cursor.hide();
            send(kind);
            assert_eq!(pointer(), (arrow(), true), "{}: shown", kind as u64);
        }
    }
}
