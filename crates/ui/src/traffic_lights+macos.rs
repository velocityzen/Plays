use std::time::Duration;

use gpui::Window;
#[cfg(feature = "smoke")]
use gpui::{Pixels, Point, point, px};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSView, NSWindow, NSWindowButton,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

const BUTTONS: [NSWindowButton; 3] = [
    NSWindowButton::CloseButton,
    NSWindowButton::MiniaturizeButton,
    NSWindowButton::ZoomButton,
];

pub fn set_visible(window: &Window, visible: bool, over: Duration) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    let buttons: Vec<_> = BUTTONS
        .into_iter()
        .filter_map(|kind| ns_window.standardWindowButton(kind))
        .collect();
    // A change to their alpha has AppKit lay them out again at once, where
    // it puts them itself and not where gpui put them
    // (`traffic_light_position`): they go back where they were.
    let placed: Vec<_> = buttons.iter().map(|button| button.frame().origin).collect();
    let alpha = if visible { 1.0 } else { 0.0 };
    NSAnimationContext::beginGrouping();
    NSAnimationContext::currentContext().setDuration(over.as_secs_f64());
    for button in &buttons {
        // Through the animator, the change fades in or out.
        button.animator().setAlphaValue(alpha);
    }
    NSAnimationContext::endGrouping();
    for (button, origin) in buttons.iter().zip(placed) {
        button.setFrameOrigin(origin);
    }
}

/// Where the close button's top-left corner is in the window, and whether
/// it shows.
#[cfg(feature = "smoke")]
pub fn placed(window: &Window) -> Option<(Point<Pixels>, bool)> {
    let ns_window = ns_window(window)?;
    let button = ns_window.standardWindowButton(NSWindowButton::CloseButton)?;
    // In the window's points, up from its bottom-left corner.
    let frame = button.convertRect_toView(button.bounds(), None);
    let top = ns_window.frame().size.height - frame.origin.y - frame.size.height;
    let top_left = point(px(frame.origin.x as f32), px(top as f32));
    Some((top_left, button.alphaValue() > 0.))
}

/// `window`'s own NSWindow.
fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    // gpui's own `Window::window_handle` returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: AppKit's handle is to the window's NSView, alive as long as
    // `window`, on the main thread, where gpui renders.
    let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) };
    view.and_then(|view| view.window())
}
