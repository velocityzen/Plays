//! Plays: where an X11 window is put, going full screen on a monitor or
//! moved by the app.

use super::*;
use crate::{point, px, size};

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Two monitors side by side, 1000 by 800 each.
fn side_by_side() -> Vec<X11Display> {
    vec![
        X11Display::monitor(1, bounds(0., 0., 1000., 800.)),
        X11Display::monitor(2, bounds(1000., 0., 1000., 800.)),
    ]
}

/// A window going full screen on another monitor moves there first, its
/// middle to the monitor's, as big as it is.
#[test]
fn a_window_moves_to_the_monitor_it_goes_full_screen_on() {
    let window = bounds(100., 100., 400., 200.);
    assert_eq!(
        fullscreen_frame(side_by_side(), window, DisplayId(2)),
        Some(bounds(1300., 300., 400., 200.))
    );
    let window = bounds(1100., 100., 400., 200.);
    assert_eq!(
        fullscreen_frame(side_by_side(), window, DisplayId(1)),
        Some(bounds(300., 300., 400., 200.))
    );
}

/// A window bigger than the monitor it goes full screen on is made to
/// fit it, across and up and down.
#[test]
fn a_window_too_big_for_the_monitor_is_made_to_fit() {
    let window = bounds(-100., -50., 1200., 900.);
    assert_eq!(
        fullscreen_frame(side_by_side(), window, DisplayId(2)),
        Some(bounds(1000., 0., 1000., 800.))
    );
    let window = bounds(200., -50., 600., 900.);
    assert_eq!(
        fullscreen_frame(side_by_side(), window, DisplayId(2)),
        Some(bounds(1200., 0., 600., 800.))
    );
}

/// A window already on the monitor it goes full screen on stays where it
/// is, and so does one asked for a monitor there isn't.
#[test]
fn a_window_on_the_monitor_or_asked_for_none_stays() {
    let window = bounds(100., 100., 400., 200.);
    assert_eq!(fullscreen_frame(side_by_side(), window, DisplayId(1)), None);
    assert_eq!(fullscreen_frame(side_by_side(), window, DisplayId(3)), None);
    assert_eq!(fullscreen_frame(Vec::new(), window, DisplayId(1)), None);
}

/// The window manager is asked for the window itself at its bounds, not
/// its frame (static gravity), with its place and size all given, by the
/// app, in the screen's pixels, rounded.
#[test]
fn the_window_manager_is_asked_for_the_window_itself_in_pixels() {
    const STATIC_GRAVITY: u32 = 10;
    const X_Y_WIDTH_HEIGHT: u32 = 0b1111 << 8;
    const FROM_APPLICATION: u32 = 1 << 12;
    assert_eq!(
        move_resize_data(bounds(10.4, 20.6, 300., 200.), 2.),
        [
            STATIC_GRAVITY | X_Y_WIDTH_HEIGHT | FROM_APPLICATION,
            21,
            41,
            600,
            400
        ]
    );
    assert_eq!(
        move_resize_data(bounds(10.2, 20.7, 300.4, 200.6), 1.),
        [
            STATIC_GRAVITY | X_Y_WIDTH_HEIGHT | FROM_APPLICATION,
            10,
            21,
            300,
            201
        ]
    );
}

/// A window left of or above the screen's corner, as on a monitor there,
/// is asked for there, not at the corner.
#[test]
fn a_window_left_of_or_above_the_corner_is_asked_for_there() {
    let data = move_resize_data(bounds(-100., -40.5, 300., 200.), 1.);
    assert_eq!((data[1] as i32, data[2] as i32), (-100, -41));
}
