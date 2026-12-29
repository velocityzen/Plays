use objc2_core_foundation::{CGPoint, CGSize};

use super::*;

/// A picture `height` points tall, `top` points under the edge of the preview.
fn picture(top: f64, height: f64) -> CGRect {
    CGRect::new(CGPoint::new(0.0, top), CGSize::new(640.0, height))
}

#[test]
fn the_controls_have_the_same_place_in_the_layout() {
    // Nine tenths down the picture.
    let nine_tenths = Some(0.9 * LAYOUT_HEIGHT);
    assert_eq!(controls_top(Some(324.0), picture(0.0, 360.0)), nine_tenths);
    assert_eq!(
        controls_top(Some(424.0), picture(100.0, 360.0)),
        nine_tenths
    );
}

#[test]
fn controls_that_are_hidden_or_under_the_picture_leave_the_subtitles() {
    assert_eq!(controls_top(None, picture(0.0, 360.0)), None);
    // In the black bar under a wide picture.
    assert_eq!(controls_top(Some(500.0), picture(100.0, 360.0)), None);
    assert_eq!(controls_top(Some(10.0), picture(0.0, 0.0)), None);
}
