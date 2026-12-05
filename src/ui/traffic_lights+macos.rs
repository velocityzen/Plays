use std::time::Duration;

use gpui::Window;
use objc2::rc::Retained;
use objc2_app_kit::{NSAnimatablePropertyContainer, NSAnimationContext, NSView, NSWindowButton};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

const BUTTONS: [NSWindowButton; 3] = [
    NSWindowButton::CloseButton,
    NSWindowButton::MiniaturizeButton,
    NSWindowButton::ZoomButton,
];

pub fn set_visible(window: &Window, visible: bool, over: Duration) {
    // gpui's own `Window::window_handle` returns something else.
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: AppKit's handle is to the window's NSView, alive as long as
    // `window`, on the main thread, where gpui renders.
    let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) };
    let Some(ns_window) = view.and_then(|view| view.window()) else {
        return;
    };
    let alpha = if visible { 1.0 } else { 0.0 };
    NSAnimationContext::beginGrouping();
    NSAnimationContext::currentContext().setDuration(over.as_secs_f64());
    for kind in BUTTONS {
        if let Some(button) = ns_window.standardWindowButton(kind) {
            // Through the animator, the change fades in or out.
            button.animator().setAlphaValue(alpha);
        }
    }
    NSAnimationContext::endGrouping();
}
