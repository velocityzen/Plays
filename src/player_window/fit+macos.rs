use gpui::{App, Pixels, Size, Window, px, size};
use objc2_app_kit::{NSAnimatablePropertyContainer, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use ui::appkit::ns_window;
use ui::motion;

/// The screen's frame less the menu bar and the Dock, as the
/// window's content.
fn visible(ns_window: &NSWindow) -> Option<NSRect> {
    Some(ns_window.screen()?.visibleFrame())
}

/// Returns the largest size of the content of `window` on its screen, without
/// the menu bar and the Dock.
///
/// Returns `None` if the window is on no screen.
pub fn room(window: &Window) -> Option<Size<Pixels>> {
    let ns_window = ns_window(window)?;
    let content = ns_window.contentRectForFrameRect(visible(&ns_window)?);
    Some(size(
        px(content.size.width as f32),
        px(content.size.height as f32),
    ))
}

/// Resizes the content of `window`, and returns `true` if this is possible.
///
/// The window keeps its center, and then moves into the visible part of the
/// screen. The change is animated, unless the user reduces motion. Videos
/// continue to play during the animation.
///
/// The resize starts after the current update of the window. gpui cannot
/// handle a new size during an update, because it continues to use the old one
/// for the layout.
pub fn set_content_size(window: &Window, content: Size<Pixels>, cx: &App) -> bool {
    let Some(ns_window) = ns_window(window) else {
        return false;
    };
    if visible(&ns_window).is_none() {
        return false;
    }
    let animated = !motion::reduced(cx);
    // Kept until it's resized, on the main thread, where foreground
    // tasks run.
    cx.foreground_executor()
        .spawn(async move { resize_to(&ns_window, content, animated) })
        .detach();
    true
}

/// Resize `ns_window` to `content`, centered where it was, inside the
/// screen's visible part: `animated`, through its animator, which steps it
/// from the main run loop, where `setFrame:display:animate:` held the main
/// thread till it was done, and the frames shown with it.
fn resize_to(ns_window: &NSWindow, content: Size<Pixels>, animated: bool) {
    let Some(visible) = visible(ns_window) else {
        return;
    };
    let wanted = NSRect::new(
        NSPoint::ZERO,
        NSSize::new(f64::from(content.width), f64::from(content.height)),
    );
    let size = ns_window.frameRectForContentRect(wanted).size;
    let frame = fitted(ns_window.frame(), size, visible);
    if animated {
        ns_window.animator().setFrame_display(frame, true);
    } else {
        ns_window.setFrame_display(frame, true);
    }
}

/// A window's frame `size` at most, centered on its frame `old`, then
/// moved inside `visible`.
fn fitted(old: NSRect, size: NSSize, visible: NSRect) -> NSRect {
    let size = NSSize::new(
        size.width.min(visible.size.width),
        size.height.min(visible.size.height),
    );
    let x = (old.origin.x + (old.size.width - size.width) / 2.).clamp(
        visible.origin.x,
        visible.origin.x + visible.size.width - size.width,
    );
    let y = (old.origin.y + (old.size.height - size.height) / 2.).clamp(
        visible.origin.y,
        visible.origin.y + visible.size.height - size.height,
    );
    NSRect::new(NSPoint::new(x, y), size)
}

#[cfg(test)]
#[path = "tests/fit+macos.rs"]
mod tests;
