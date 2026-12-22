use super::*;

/// The frame of what `fingers` scrolled, or of nothing scrolled.
fn frame(fingers: &mut Fingers, scrolled: bool) -> TouchPhase {
    fingers.frame(AxisSource::Finger, scrolled).0
}

#[test]
fn fingers_start_scrolling_go_on_and_lift() {
    let mut fingers = Fingers::default();
    assert_eq!(frame(&mut fingers, true), TouchPhase::Started);
    assert_eq!(frame(&mut fingers, true), TouchPhase::Moved);
    // A frame of the mouse moving, say, isn't of them.
    assert_eq!(frame(&mut fingers, false), TouchPhase::Moved);
    fingers.lifted = true;
    assert_eq!(frame(&mut fingers, false), TouchPhase::Ended);
    assert_eq!(frame(&mut fingers, false), TouchPhase::Moved, "ended once");
    assert_eq!(frame(&mut fingers, true), TouchPhase::Started, "and again");
}

#[test]
fn fingers_that_stop_one_way_go_on_the_other() {
    let mut fingers = Fingers::default();
    frame(&mut fingers, true);
    fingers.lifted = true;
    assert_eq!(frame(&mut fingers, true), TouchPhase::Moved);
    assert_eq!(frame(&mut fingers, false), TouchPhase::Moved, "not lifted");
}

#[test]
fn a_wheel_neither_starts_nor_ends() {
    let mut fingers = Fingers::default();
    for source in [
        AxisSource::Wheel,
        AxisSource::Continuous,
        AxisSource::WheelTilt,
    ] {
        assert_eq!(fingers.frame(source, true).0, TouchPhase::Moved);
        fingers.lifted = true;
        assert_eq!(fingers.frame(source, false).0, TouchPhase::Moved);
    }
}

#[test]
fn each_frame_says_which_way_the_fingers_go() {
    let mut fingers = Fingers::default();
    fingers.inverted = true;
    assert!(fingers.frame(AxisSource::Finger, true).1);
    assert!(!fingers.frame(AxisSource::Finger, true).1);
}
