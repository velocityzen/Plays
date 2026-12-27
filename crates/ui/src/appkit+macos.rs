//! The AppKit objects behind the windows of gpui.
//!
//! Use them for features of macOS that gpui does not provide.

use gpui::Window;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Returns the content view of a window, or `None` if the window has no AppKit
/// view.
pub fn ns_view(window: &Window) -> Option<Retained<NSView>> {
    // gpui's own `Window::window_handle` returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: AppKit's handle is to the window's NSView, alive as long as
    // `window`, on the main thread, where gpui's windows are.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }
}

/// Returns the `NSWindow` of a window, or `None` if there is none.
pub fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    ns_view(window)?.window()
}
