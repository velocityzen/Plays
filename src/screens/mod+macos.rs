use std::ffi::c_void;

use gpui::{App, Bounds, Pixels, Point, Window, px};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSScreen, NSWindow};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, ns_string};
use ui::appkit::ns_window;

/// Returns the `CGDirectDisplayID` of the screen with the mouse, or `None`
/// outside the main thread.
pub fn with_mouse() -> Option<u32> {
    mouse().map(|(screen, _)| screen)
}

/// Returns the `CGDirectDisplayID` of the screen with the mouse, and the
/// position of the mouse from its top left corner.
///
/// Returns `None` outside the main thread.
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

/// Returns the `CGDirectDisplayID` and the name of each screen.
///
/// The list is empty outside the main thread, because AppKit is not safe
/// there. Tests run on other threads.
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

/// Returns the width and the height of the screen `id` in pixels.
///
/// Returns `None` if there is no such screen, or outside the main thread.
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

/// Returns `true` if the screen `id` can show colors brighter than the white
/// of SDR.
///
/// This is the case for an XDR screen, and for an external HDR screen with
/// High Dynamic Range turned on. The result is `false` outside the main
/// thread.
pub fn shows_hdr(id: u32) -> bool {
    screen(id).is_some_and(|screen| {
        screen.maximumPotentialExtendedDynamicRangeColorComponentValue() > 1.0
    })
}

/// Returns `true` if the screen `id` is a part of the Mac. The result is
/// `false` outside the main thread.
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

/// The NSScreen of screen `id`.
fn screen(id: u32) -> Option<Retained<NSScreen>> {
    let mtm = MainThreadMarker::new()?;
    NSScreen::screens(mtm)
        .iter()
        .find(|screen| number(screen) == Some(id))
}

/// Moves `window` to the center of the screen `id`, without the menu bar and
/// the Dock.
///
/// The window gets smaller if it does not fit. It moves after the current work
/// of the app ends. Nothing happens if the screen is not connected.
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

/// Moves `window` to `bounds`, relative to the top left corner of the screen
/// `id`.
///
/// It moves after the current work of the app ends. Nothing happens if the
/// screen is not connected.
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

/// Returns `false`, because macOS lets an app place its windows.
pub fn placed_by_compositor() -> bool {
    false
}
