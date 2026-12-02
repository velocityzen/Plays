use gpui::{App, Pixels, Size, Window, px, size};
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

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

/// The screen's frame less the menu bar and the Dock, as the
/// window's content.
fn visible(ns_window: &NSWindow) -> Option<NSRect> {
    Some(ns_window.screen()?.visibleFrame())
}

pub fn room(window: &Window) -> Option<Size<Pixels>> {
    let ns_window = ns_window(window)?;
    let content = ns_window.contentRectForFrameRect(visible(&ns_window)?);
    Some(size(
        px(content.size.width as f32),
        px(content.size.height as f32),
    ))
}

/// Whether it could: centered where the window was, then moved
/// back inside the screen's visible part, animated.
///
/// Animating runs right through, and AppKit tells gpui each size on
/// the way, which gpui can't take while the window is being updated
/// (it would keep laying the window out at its old size). So, as
/// gpui's own `Window::resize` does, this resizes it once the update
/// is over.
pub fn set_content_size(window: &Window, content: Size<Pixels>, cx: &App) -> bool {
    let Some(ns_window) = ns_window(window) else {
        return false;
    };
    if visible(&ns_window).is_none() {
        return false;
    }
    // Kept until it's animated, on the main thread, where foreground
    // tasks run.
    cx.foreground_executor()
        .spawn(async move { animate_to(&ns_window, content) })
        .detach();
    true
}

/// Animate `ns_window` to `content`, centered where it was, inside the
/// screen's visible part.
fn animate_to(ns_window: &NSWindow, content: Size<Pixels>) {
    let Some(visible) = visible(ns_window) else {
        return;
    };
    let old = ns_window.frame();
    let wanted = NSRect::new(
        NSPoint::ZERO,
        NSSize::new(f64::from(content.width), f64::from(content.height)),
    );
    let mut frame = ns_window.frameRectForContentRect(wanted);
    frame.size.width = frame.size.width.min(visible.size.width);
    frame.size.height = frame.size.height.min(visible.size.height);
    frame.origin.x = (old.origin.x + (old.size.width - frame.size.width) / 2.).clamp(
        visible.origin.x,
        visible.origin.x + visible.size.width - frame.size.width,
    );
    frame.origin.y = (old.origin.y + (old.size.height - frame.size.height) / 2.).clamp(
        visible.origin.y,
        visible.origin.y + visible.size.height - frame.size.height,
    );
    ns_window.setFrame_display_animate(frame, true, true);
}
