use gpui::{point, px};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::super::os::{self, from_top_left};

#[test]
fn appkit_is_asked_the_screens_names_on_the_main_thread_only() {
    // Tests run off it, as this one does.
    assert!(os::names().is_empty());
    assert_eq!(os::with_mouse(), None);
    assert_eq!(os::mouse(), None);
}

#[test]
fn a_point_on_a_screen_is_from_its_top_left() {
    // Above and right of the main screen, AppKit's start at its bottom left.
    let frame = NSRect::new(NSPoint::new(1920., 1080.), NSSize::new(2560., 1440.));
    assert_eq!(
        from_top_left(frame, NSPoint::new(2020., 2400.)),
        point(px(100.), px(120.))
    );
}
