//! Plays: a window in the shape it holds as the user resizes it
//! (`Window::hold_shape`, see PLAYS.md).

use cocoa::{
    appkit::{NSScreen, NSWindow},
    base::{id, nil},
    foundation::NSSize,
};
use objc::{
    msg_send,
    runtime::{BOOL, NO, Object, Sel},
    sel, sel_impl,
};

use super::get_window_state;
use crate::{Pixels, Size};

/// The frame a window goes to as the user drags it to one `to` big. AppKit
/// asks this of other changes too, a zoom's say, which go as they are.
pub(super) extern "C" fn window_will_resize(this: &Object, _: Sel, _: id, to: NSSize) -> NSSize {
    let dragged: BOOL = unsafe { msg_send![this, inLiveResize] };
    if dragged == NO {
        return to;
    }
    let state = unsafe { get_window_state(this) };
    let mut lock = state.lock();
    let (window, content) = (lock.native_window, lock.content_size());
    let (frame, screen) = unsafe { (NSWindow::frame(window).size, window.screen()) };
    // What the system draws around the content: nothing, where that goes
    // under its title bar.
    let around = Size::<Pixels>::from(frame) - content;
    let most = (screen != nil).then(|| {
        let visible = unsafe { screen.visibleFrame() }.size;
        Size::<Pixels>::from(visible) - around
    });
    let asked = Size::<Pixels>::from(to) - around;
    let held = lock.shape_hold.resized(content, asked, most) + around;
    NSSize::new(held.width.to_f64(), held.height.to_f64())
}

/// The user let go of the window's edge.
pub(super) extern "C" fn window_did_end_live_resize(this: &Object, _: Sel, _: id) {
    let state = unsafe { get_window_state(this) };
    state.lock().shape_hold.let_go();
}
