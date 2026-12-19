//! Plays: where an X11 window is put, going full screen on a monitor or
//! moved by the app (see PLAYS.md).

use super::X11Display;
use crate::{Bounds, DisplayId, Pixels, PlatformDisplay as _};

/// Where a window at `bounds` moves before going full screen on
/// `display`, as window managers put a window full screen on the monitor
/// it is on: its middle to the monitor's, as big as it is or as fits.
/// Nowhere where it is on that monitor already, or no monitor is that
/// display.
pub(super) fn fullscreen_frame(
    displays: Vec<X11Display>,
    bounds: Bounds<Pixels>,
    display: DisplayId,
) -> Option<Bounds<Pixels>> {
    let on = X11Display::of(displays.clone(), bounds).map(|on| on.id());
    if on == Some(display) {
        return None;
    }
    let there = displays.iter().find(|found| found.id() == display)?;
    let room = there.bounds();
    let size = bounds.size.min(&room.size);
    Some(Bounds::centered_at(room.center(), size))
}

/// What `_NET_MOVERESIZE_WINDOW` sends to have the window manager put
/// the window itself at `bounds`, rather than its frame (static
/// gravity), in the screen's pixels at `scale_factor`.
pub(super) fn move_resize_data(bounds: Bounds<Pixels>, scale_factor: f32) -> [u32; 5] {
    const STATIC_GRAVITY: u32 = 10;
    const X_Y_WIDTH_HEIGHT: u32 = 0xf << 8;
    const FROM_APPLICATION: u32 = 1 << 12;
    let bounds = bounds.scale(scale_factor);
    [
        STATIC_GRAVITY | X_Y_WIDTH_HEIGHT | FROM_APPLICATION,
        bounds.origin.x.0.round() as i32 as u32,
        bounds.origin.y.0.round() as i32 as u32,
        bounds.size.width.0.round() as u32,
        bounds.size.height.0.round() as u32,
    ]
}

#[cfg(test)]
#[path = "tests/placing.rs"]
mod tests;
