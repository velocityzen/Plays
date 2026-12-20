//! Plays: a window full screen over its display, put back where it was, on
//! a screen still there.

use super::*;
use cocoa::appkit::NSApplicationPresentationOptions as Options;

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// Where `frame` is and how big, to compare.
fn parts(frame: NSRect) -> (f64, f64, f64, f64) {
    (
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    )
}

/// Two screens side by side, 1000 by 800 each.
fn screens() -> Vec<NSRect> {
    vec![rect(0., 0., 1000., 800.), rect(1000., 0., 1000., 800.)]
}

/// Where windows go on the window's screen: the first, but for the menu
/// bar and the Dock.
fn area() -> Option<NSRect> {
    Some(rect(0., 80., 1000., 690.))
}

/// A frame on a screen, all of it or any of it, stays where it is.
#[test]
fn a_frame_on_a_screen_stays_where_it_is() {
    for frame in [
        rect(100., 100., 400., 300.),
        rect(900., 100., 400., 300.),
        rect(1900., 700., 400., 300.),
        rect(-300., -200., 400., 300.),
    ] {
        assert_eq!(parts(on_screens(frame, &screens(), area())), parts(frame));
    }
}

/// A frame on no screen any more, as its screen has gone, is centered
/// where windows go on the window's screen.
#[test]
fn a_frame_on_no_screen_is_centered_on_the_windows_screen() {
    let frame = rect(2100., 300., 400., 300.);
    assert_eq!(
        parts(on_screens(frame, &screens(), area())),
        (300., 275., 400., 300.)
    );
}

/// A frame only touching a screen's side is on no screen.
#[test]
fn a_frame_only_touching_a_screen_is_on_none() {
    for frame in [
        rect(2000., 300., 400., 300.),
        rect(-400., 300., 400., 300.),
        rect(300., 800., 400., 300.),
        rect(300., -300., 400., 300.),
    ] {
        assert_eq!(
            parts(on_screens(frame, &screens(), area())),
            (300., 275., 400., 300.)
        );
    }
}

/// A frame on no screen, bigger than where windows go on the window's
/// screen, is made to fit there, as much of it as fits.
#[test]
fn a_frame_too_big_for_the_windows_screen_is_made_to_fit() {
    let frame = rect(3000., 0., 1600., 500.);
    assert_eq!(
        parts(on_screens(frame, &screens(), area())),
        (0., 175., 1000., 500.)
    );
    let frame = rect(3000., 0., 600., 1000.);
    assert_eq!(
        parts(on_screens(frame, &screens(), area())),
        (200., 80., 600., 690.)
    );
}

/// With the window on no screen, or no screens at all, a frame on none
/// stays as it is.
#[test]
fn with_the_window_on_no_screen_a_frame_stays_as_it_is() {
    let frame = rect(2100., 300., 400., 300.);
    assert_eq!(parts(on_screens(frame, &screens(), None)), parts(frame));
    assert_eq!(parts(on_screens(frame, &[], None)), parts(frame));
    assert_eq!(
        parts(on_screens(frame, &[], area())),
        (300., 275., 400., 300.),
        "with no screens it is on none, and goes to the window's"
    );
}

/// Covering its display, a window has the menu bar and the Dock hide till
/// the mouse goes to them, and nothing else.
#[test]
fn covering_auto_hides_the_menu_bar_and_the_dock() {
    let options = Options::NSApplicationPresentationAutoHideMenuBar
        | Options::NSApplicationPresentationAutoHideDock;
    assert_eq!(COVERING_PRESENTATION, options.bits());
}
