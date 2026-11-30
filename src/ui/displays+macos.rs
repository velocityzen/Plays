use std::ffi::{CStr, c_char};

use gpui::{App, Bounds, Pixels, Window};
use objc::runtime::{BOOL, Object, YES};
use objc::{class, msg_send, sel, sel_impl};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

/// The `CGDirectDisplayID` of the screen with the mouse, asked on the
/// main thread only, as `names` is.
pub fn with_mouse() -> Option<u32> {
    // SAFETY: as in `names`; the point and frames are plain structs,
    // both in AppKit's global coordinates.
    unsafe {
        let main: BOOL = msg_send![class!(NSThread), isMainThread];
        if main != YES {
            return None;
        }
        let mouse: Point = msg_send![class!(NSEvent), mouseLocation];
        let screens: *mut Object = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![screens, count];
        (0..count)
            .map(|index| -> *mut Object { msg_send![screens, objectAtIndex: index] })
            .find(|&screen| {
                let frame: Rect = msg_send![screen, frame];
                (frame.x..frame.x + frame.width).contains(&mouse.x)
                    && (frame.y..frame.y + frame.height).contains(&mouse.y)
            })
            .and_then(|screen| number(screen))
    }
}

/// Each screen's `CGDirectDisplayID` and its name, asked on the main
/// thread only, where gpui runs the app. Tests run on threads of their
/// own, many at once, and AppKit asked from them at once breaks its
/// heap; their displays aren't the screens anyway.
pub fn names() -> Vec<(u32, String)> {
    // SAFETY: NSThread says which thread this is from any; the rest is
    // AppKit on the main thread, and the screens and strings are
    // autoreleased objects read right away.
    unsafe {
        let main: BOOL = msg_send![class!(NSThread), isMainThread];
        if main != YES {
            return Vec::new();
        }
        let screens: *mut Object = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![screens, count];
        (0..count)
            .filter_map(|index| {
                let screen: *mut Object = msg_send![screens, objectAtIndex: index];
                let name: *mut Object = msg_send![screen, localizedName];
                Some((number(screen)?, string(name)?))
            })
            .collect()
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayIsBuiltin(display: u32) -> u32;
}

/// Whether display `id` is the Mac's own, asked on the main thread only,
/// as `names` is: tests' displays aren't the screens, though their ids
/// may be a screen's.
pub fn is_built_in(id: u32) -> bool {
    // SAFETY: NSThread says which thread this is from any, and Core
    // Graphics answers for any id, one of no display with 0.
    unsafe {
        let main: BOOL = msg_send![class!(NSThread), isMainThread];
        main == YES && CGDisplayIsBuiltin(id) != 0
    }
}

/// The screen's `CGDirectDisplayID`.
unsafe fn number(screen: *mut Object) -> Option<u32> {
    // SAFETY: as in `names`.
    unsafe {
        let key: *mut Object =
            msg_send![class!(NSString), stringWithUTF8String: c"NSScreenNumber".as_ptr()];
        let description: *mut Object = msg_send![screen, deviceDescription];
        let number: *mut Object = msg_send![description, objectForKey: key];
        if number.is_null() {
            return None;
        }
        let id: u32 = msg_send![number, unsignedIntValue];
        Some(id)
    }
}

unsafe fn string(string: *mut Object) -> Option<String> {
    if string.is_null() {
        return None;
    }
    // SAFETY: an NSString's UTF-8 lives as long as it does.
    unsafe {
        let utf8: *const c_char = msg_send![string, UTF8String];
        (!utf8.is_null()).then(|| CStr::from_ptr(utf8).to_string_lossy().into_owned())
    }
}

/// The NSWindow of `window`.
fn ns_window(window: &Window) -> Option<*mut Object> {
    // gpui's own `Window::window_handle` returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let view = handle.ns_view.as_ptr().cast::<Object>();
    // SAFETY: `view` is the window's NSView, alive as long as `window`,
    // on the main thread.
    let ns_window: *mut Object = unsafe { msg_send![view, window] };
    (!ns_window.is_null()).then_some(ns_window)
}

/// The NSScreen of display `id`.
fn screen(id: u32) -> Option<*mut Object> {
    // SAFETY: as in `names`.
    unsafe {
        let screens: *mut Object = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![screens, count];
        (0..count)
            .map(|index| -> *mut Object { msg_send![screens, objectAtIndex: index] })
            .find(|&screen| number(screen) == Some(id))
    }
}

pub fn move_to(window: &Window, id: u32, cx: &App) {
    let (Some(ns_window), Some(screen)) = (ns_window(window), screen(id)) else {
        return;
    };
    // SAFETY: both are alive while `window` is, on the main thread.
    let moved = unsafe {
        let area: Rect = msg_send![screen, visibleFrame];
        let frame: Rect = msg_send![ns_window, frame];
        let (width, height) = (frame.width.min(area.width), frame.height.min(area.height));
        Rect {
            x: area.x + (area.width - width) / 2.0,
            y: area.y + (area.height - height) / 2.0,
            width,
            height,
        }
    };
    set_frame(ns_window, moved, cx);
}

pub fn put(window: &Window, id: u32, bounds: Bounds<Pixels>, cx: &App) {
    let (Some(ns_window), Some(screen)) = (ns_window(window), screen(id)) else {
        return;
    };
    // SAFETY: as in `move_to`. AppKit's frames start at the bottom left
    // of the main screen; gpui's bounds at the top left of their own.
    let frame = unsafe {
        let display: Rect = msg_send![screen, frame];
        let (width, height) = (f64::from(bounds.size.width), f64::from(bounds.size.height));
        Rect {
            x: display.x + f64::from(bounds.origin.x),
            y: display.y + display.height - f64::from(bounds.origin.y) - height,
            width,
            height,
        }
    };
    set_frame(ns_window, frame, cx);
}

/// Give `ns_window` `frame` once Plays is done with what it's doing, as
/// gpui toggles full screen: AppKit says the window moved as it moves it,
/// which gpui doesn't hear while Plays runs, and would take it to be on the
/// display it left.
fn set_frame(ns_window: *mut Object, frame: Rect, cx: &App) {
    // SAFETY: kept until its frame is set, on the main thread.
    let _: *mut Object = unsafe { msg_send![ns_window, retain] };
    cx.foreground_executor()
        .spawn(async move {
            // SAFETY: retained above; foreground tasks run on the main
            // thread too.
            unsafe {
                let _: () = msg_send![ns_window, setFrame: frame display: YES];
                let _: () = msg_send![ns_window, release];
            }
        })
        .detach();
}

/// Never: macOS leaves windows where Plays puts them.
pub fn placed_by_compositor() -> bool {
    false
}
