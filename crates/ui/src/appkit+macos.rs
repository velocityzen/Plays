//! AppKit's own objects behind gpui's windows, for what gpui has no way to
//! ask of them.

use gpui::Window;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// `window`'s content view.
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

/// `window`'s own NSWindow.
pub fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    ns_view(window)?.window()
}
