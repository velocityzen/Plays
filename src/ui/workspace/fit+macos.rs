use gpui::{App, Pixels, Size, Window, px, size};
use objc::runtime::{Object, YES};
use objc::{msg_send, sel, sel_impl};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[repr(C)]
#[derive(Clone, Copy)]
struct NSRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn ns_window(window: &Window) -> Option<*mut Object> {
    // gpui's own `Window::window_handle` returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let view = handle.ns_view.as_ptr().cast::<Object>();
    // SAFETY: `view` is the window's NSView, alive as long as
    // `window`, and this runs on the main thread.
    let ns_window: *mut Object = unsafe { msg_send![view, window] };
    (!ns_window.is_null()).then_some(ns_window)
}

/// The screen's frame less the menu bar and the Dock, as the
/// window's content.
fn visible(ns_window: *mut Object) -> Option<NSRect> {
    // SAFETY: a live window, on the main thread.
    unsafe {
        let screen: *mut Object = msg_send![ns_window, screen];
        if screen.is_null() {
            return None;
        }
        let frame: NSRect = msg_send![screen, visibleFrame];
        Some(frame)
    }
}

pub fn room(window: &Window) -> Option<Size<Pixels>> {
    let ns_window = ns_window(window)?;
    let visible = visible(ns_window)?;
    // SAFETY: a live window, on the main thread.
    let content: NSRect = unsafe { msg_send![ns_window, contentRectForFrameRect: visible] };
    Some(size(px(content.width as f32), px(content.height as f32)))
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
    if visible(ns_window).is_none() {
        return false;
    }
    // SAFETY: a live window, on the main thread; released once the
    // task below is done with it.
    let _: *mut Object = unsafe { msg_send![ns_window, retain] };
    cx.foreground_executor()
        .spawn(async move {
            animate_to(ns_window, content);
            // SAFETY: retained above, on the main thread.
            let _: () = unsafe { msg_send![ns_window, release] };
        })
        .detach();
    true
}

/// Animate `ns_window` to `content`, centered where it was, inside the
/// screen's visible part.
fn animate_to(ns_window: *mut Object, content: Size<Pixels>) {
    let Some(visible) = visible(ns_window) else {
        return;
    };
    // SAFETY: a window retained by the caller, on the main thread.
    unsafe {
        let old: NSRect = msg_send![ns_window, frame];
        let wanted = NSRect {
            x: 0.,
            y: 0.,
            width: f64::from(content.width),
            height: f64::from(content.height),
        };
        let mut frame: NSRect = msg_send![ns_window, frameRectForContentRect: wanted];
        frame.width = frame.width.min(visible.width);
        frame.height = frame.height.min(visible.height);
        frame.x = (old.x + (old.width - frame.width) / 2.)
            .clamp(visible.x, visible.x + visible.width - frame.width);
        frame.y = (old.y + (old.height - frame.height) / 2.)
            .clamp(visible.y, visible.y + visible.height - frame.height);
        let _: () = msg_send![ns_window, setFrame: frame display: YES animate: YES];
    }
}
