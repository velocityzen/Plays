use std::time::Duration;

use gpui::Window;
#[cfg(feature = "smoke")]
use gpui::{Pixels, Point, point, px};
use objc2_app_kit::{NSAnimatablePropertyContainer, NSAnimationContext, NSWindowButton};

use crate::appkit::ns_window;

const BUTTONS: [NSWindowButton; 3] = [
    NSWindowButton::CloseButton,
    NSWindowButton::MiniaturizeButton,
    NSWindowButton::ZoomButton,
];

/// Fades the traffic lights of a window in or out, without moving them.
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

/// Returns the position of the top left corner of the close button in the
/// window, and whether the button is visible.
#[cfg(feature = "smoke")]
pub fn close_button_position(window: &Window) -> Option<(Point<Pixels>, bool)> {
    let ns_window = ns_window(window)?;
    let button = ns_window.standardWindowButton(NSWindowButton::CloseButton)?;
    // In the window's points, up from its bottom-left corner.
    let frame = button.convertRect_toView(button.bounds(), None);
    let top = ns_window.frame().size.height - frame.origin.y - frame.size.height;
    let top_left = point(px(frame.origin.x as f32), px(top as f32));
    Some((top_left, button.alphaValue() > 0.))
}
