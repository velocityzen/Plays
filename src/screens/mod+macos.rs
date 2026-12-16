use std::ffi::c_void;

use gpui::{App, Bounds, Pixels, Point, Window, px};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSScreen, NSView, NSWindow};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, ns_string};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The `CGDirectDisplayID` of the screen with the mouse, asked on the
/// main thread only, as `names` is.
pub fn with_mouse() -> Option<u32> {
    mouse().map(|(screen, _)| screen)
}

/// The `CGDirectDisplayID` of the screen with the mouse and where on it
/// the mouse is (`from_top_left`), asked on the main thread only, as
/// `names` is.
pub fn mouse() -> Option<(u32, Point<Pixels>)> {
    let mtm = MainThreadMarker::new()?;
    // Both in AppKit's global coordinates.
    let mouse = NSEvent::mouseLocation();
    let screen = NSScreen::screens(mtm)
        .iter()
        .find(|screen| contains(screen.frame(), mouse))?;
    Some((number(&screen)?, from_top_left(screen.frame(), mouse)))
}

/// Where `point`, in AppKit's global coordinates, which start at the
/// bottom left of the main screen, is on the screen of `frame`: from its
/// top left, as gpui has windows' bounds.
pub(crate) fn from_top_left(frame: NSRect, point: NSPoint) -> Point<Pixels> {
    gpui::point(
        px((point.x - frame.origin.x) as f32),
        px((frame.origin.y + frame.size.height - point.y) as f32),
    )
}

/// Whether `frame` holds `point`, its left and bottom edges but not its
/// right and top.
pub(crate) fn contains(frame: NSRect, point: NSPoint) -> bool {
    (frame.origin.x..frame.origin.x + frame.size.width).contains(&point.x)
        && (frame.origin.y..frame.origin.y + frame.size.height).contains(&point.y)
}

/// Each screen's `CGDirectDisplayID` and its name, asked on the main
/// thread only, where gpui runs the app. Tests run on threads of their
/// own, many at once, and AppKit asked from them at once breaks its
/// heap; their screens aren't the system's anyway.
pub fn names() -> Vec<(u32, String)> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    NSScreen::screens(mtm)
        .iter()
        .filter_map(|screen| Some((number(&screen)?, screen.localizedName().to_string())))
        .collect()
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayIsBuiltin(screen: u32) -> u32;
    fn CGDisplayCopyDisplayMode(screen: u32) -> *mut c_void;
    fn CGDisplayModeGetPixelWidth(mode: *mut c_void) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: *mut c_void) -> usize;
    fn CGDisplayModeRelease(mode: *mut c_void);
}

/// The pixels across and down that screen `id` shows now, as macOS says,
/// asked on the main thread only, as `names` is.
pub fn pixels(id: u32) -> Option<(u32, u32)> {
    MainThreadMarker::new()?;
    // SAFETY: Core Graphics answers for any id, null for one of no
    // screen; the mode copied is let go of once read.
    unsafe {
        let mode = CGDisplayCopyDisplayMode(id);
        if mode.is_null() {
            return None;
        }
        let pixels = (
            CGDisplayModeGetPixelWidth(mode),
            CGDisplayModeGetPixelHeight(mode),
        );
        CGDisplayModeRelease(mode);
        Some((u32::try_from(pixels.0).ok()?, u32::try_from(pixels.1).ok()?))
    }
}

/// Whether screen `id` shows HDR: it can show more than SDR's white (its
/// potential EDR headroom), as an XDR screen can, or an HDR one where it
/// is set to.
pub fn shows_hdr(id: u32) -> bool {
    screen(id).is_some_and(|screen| {
        screen.maximumPotentialExtendedDynamicRangeColorComponentValue() > 1.0
    })
}

/// Whether screen `id` is the Mac's own, asked on the main thread only,
/// as `names` is: tests' screens aren't the system's, though their ids
/// may be a screen's.
pub fn is_built_in(id: u32) -> bool {
    // SAFETY: Core Graphics answers for any id, one of no screen with 0.
    MainThreadMarker::new().is_some() && unsafe { CGDisplayIsBuiltin(id) } != 0
}

/// The screen's `CGDirectDisplayID`.
pub(crate) fn number(screen: &NSScreen) -> Option<u32> {
    let number = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?;
    Some(number.downcast::<NSNumber>().ok()?.unsignedIntValue())
}

/// The NSWindow of `window`.
fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    // gpui's own `Window::window_handle` returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: AppKit's handle is to the window's NSView, alive as long as
    // `window`, on the main thread.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }?.window()
}

/// The NSScreen of screen `id`.
fn screen(id: u32) -> Option<Retained<NSScreen>> {
    let mtm = MainThreadMarker::new()?;
    NSScreen::screens(mtm)
        .iter()
        .find(|screen| number(screen) == Some(id))
}

pub fn move_to(window: &Window, id: u32, cx: &App) {
    let (Some(ns_window), Some(screen)) = (ns_window(window), screen(id)) else {
        return;
    };
    let area = screen.visibleFrame();
    let frame = ns_window.frame();
    let size = NSSize::new(
        frame.size.width.min(area.size.width),
        frame.size.height.min(area.size.height),
    );
    let at = NSPoint::new(
        area.origin.x + (area.size.width - size.width) / 2.0,
        area.origin.y + (area.size.height - size.height) / 2.0,
    );
    set_frame(ns_window, NSRect::new(at, size), cx);
}

pub fn put(window: &Window, id: u32, bounds: Bounds<Pixels>, cx: &App) {
    let (Some(ns_window), Some(screen)) = (ns_window(window), screen(id)) else {
        return;
    };
    // AppKit's frames start at the bottom left of the main screen; gpui's
    // bounds at the top left of their own.
    let frame = screen.frame();
    let size = NSSize::new(f64::from(bounds.size.width), f64::from(bounds.size.height));
    let at = NSPoint::new(
        frame.origin.x + f64::from(bounds.origin.x),
        frame.origin.y + frame.size.height - f64::from(bounds.origin.y) - size.height,
    );
    set_frame(ns_window, NSRect::new(at, size), cx);
}

/// Give `ns_window` `frame` once Plays is done with what it's doing, as
/// gpui toggles full screen: AppKit says the window moved as it moves it,
/// which gpui doesn't hear while Plays runs, and would take it to be on the
/// screen it left.
fn set_frame(ns_window: Retained<NSWindow>, frame: NSRect, cx: &App) {
    // Kept until its frame is set, on the main thread, where foreground
    // tasks run.
    cx.foreground_executor()
        .spawn(async move { ns_window.setFrame_display(frame, true) })
        .detach();
}

/// Never: macOS leaves windows where Plays puts them.
pub fn placed_by_compositor() -> bool {
    false
}
