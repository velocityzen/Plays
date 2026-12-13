use super::*;

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// A screen's visible part: below a 33-point menu bar, over a 75-point
/// Dock.
const VISIBLE: NSRect = NSRect::new(NSPoint::new(0., 75.), NSSize::new(1728., 1009.));

#[test]
fn a_window_grows_centered_where_it_was() {
    let old = rect(500., 400., 400., 300.);
    let fitted = fitted(old, NSSize::new(800., 500.), VISIBLE);
    assert_eq!(fitted, rect(300., 300., 800., 500.));
}

#[test]
fn a_window_grown_past_the_screens_edge_is_moved_back_inside_its_visible_part() {
    let near_the_corner = rect(1500., 900., 200., 150.);
    let fitted = fitted(near_the_corner, NSSize::new(800., 500.), VISIBLE);
    assert_eq!(fitted, rect(928., 584., 800., 500.));
    let under_the_dock = rect(10., 80., 200., 150.);
    let fitted = super::fitted(under_the_dock, NSSize::new(800., 500.), VISIBLE);
    assert_eq!(fitted.origin, NSPoint::new(0., 75.));
}

#[test]
fn a_window_bigger_than_the_screens_visible_part_takes_all_of_it() {
    let old = rect(500., 400., 400., 300.);
    let fitted = fitted(old, NSSize::new(3840., 2160.), VISIBLE);
    assert_eq!(fitted, VISIBLE);
    let wide = super::fitted(old, NSSize::new(3000., 400.), VISIBLE);
    assert_eq!(wide, rect(0., 350., 1728., 400.));
}

#[test]
fn a_window_on_a_second_screen_stays_inside_that_screens_visible_part() {
    let second = rect(1728., 0., 1920., 1080.);
    let near_its_right = rect(3500., 500., 200., 150.);
    let fitted = fitted(near_its_right, NSSize::new(800., 500.), second);
    assert_eq!(fitted, rect(2848., 325., 800., 500.));
    let near_its_left = rect(1730., 500., 100., 100.);
    let fitted = super::fitted(near_its_left, NSSize::new(800., 500.), second);
    assert_eq!(fitted.origin.x, 1728.);
}
