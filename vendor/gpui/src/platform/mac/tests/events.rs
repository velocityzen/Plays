use std::ffi::c_void;

use objc::class;

use super::*;

unsafe extern "C" {
    fn CGEventCreateScrollWheelEvent2(
        source: *const c_void,
        units: u32,
        wheels: u32,
        down: i32,
        right: i32,
        in_: i32,
    ) -> *mut c_void;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventSetType(event: *mut c_void, kind: u32);
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventSetDoubleValueField(event: *mut c_void, field: u32, value: f64);
    fn CFRelease(object: *const c_void);
}

/// Fields of a scroll event, by Core Graphics' numbers: how the fingers'
/// touch goes, how it scrolls on after, and whether it scrolls the other
/// way than they go.
const TOUCH: u32 = 99;
const MOMENTUM: u32 = 123;
const INVERTED: u32 = 137;

/// The event of a scroll of 3 pixels up and 4 left, with these `fields`.
fn scroll(fields: &[(u32, i64)]) -> ScrollWheelEvent {
    let event = unsafe {
        let event = CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 2, 3, 4, 0);
        assert!(!event.is_null());
        for (field, value) in fields {
            CGEventSetIntegerValueField(event, *field, *value);
        }
        let native: id = msg_send![class!(NSEvent), eventWithCGEvent: event];
        let read = PlatformInput::from_native(native, Some(px(100.)));
        CFRelease(event);
        read
    };
    match event {
        Some(PlatformInput::ScrollWheel(event)) => event,
        other => panic!("a scroll, not {other:?}"),
    }
}

/// Fields of a gesture's event, by Core Graphics' numbers: what gesture it
/// is, how much it magnifies, and how the fingers' touch goes.
const GESTURE: u32 = 110;
const MAGNIFICATION: u32 = 113;
const GESTURE_TOUCH: u32 = 132;

/// A pinch that magnifies by `magnification`, in `touch`'s phase.
fn pinch(magnification: f64, touch: i64) -> PinchEvent {
    const GESTURE_EVENT: u32 = 29;
    const MAGNIFY: i64 = 8;
    let event = unsafe {
        let event = CGEventCreate(std::ptr::null());
        assert!(!event.is_null());
        CGEventSetType(event, GESTURE_EVENT);
        CGEventSetIntegerValueField(event, GESTURE, MAGNIFY);
        CGEventSetDoubleValueField(event, MAGNIFICATION, magnification);
        CGEventSetIntegerValueField(event, GESTURE_TOUCH, touch);
        let native: id = msg_send![class!(NSEvent), eventWithCGEvent: event];
        let read = PlatformInput::from_native(native, Some(px(100.)));
        CFRelease(event);
        read
    };
    match event {
        Some(PlatformInput::Pinch(event)) => event,
        other => panic!("a pinch, not {other:?}"),
    }
}

#[test]
fn a_pinch_says_how_much_it_magnifies_from_its_start_to_its_end() {
    for (touch, phase) in [
        (1, TouchPhase::Started),
        (2, TouchPhase::Moved),
        (4, TouchPhase::Ended),
        (8, TouchPhase::Ended),
    ] {
        for magnification in [0.25, -0.5, 0.] {
            let event = pinch(magnification, touch);
            assert_eq!(event.phase, phase, "{touch}");
            assert_eq!(event.delta, magnification as f32);
        }
    }
}

#[test]
fn a_touch_starts_moves_and_ends_even_as_the_system_takes_it() {
    let phase = |touch| scroll(&[(TOUCH, touch)]).touch_phase;
    assert_eq!(phase(128), TouchPhase::Started, "it may begin");
    assert_eq!(phase(1), TouchPhase::Started);
    assert_eq!(phase(2), TouchPhase::Moved);
    assert_eq!(phase(4), TouchPhase::Ended);
    assert_eq!(phase(8), TouchPhase::Ended, "canceled");
    assert_eq!(phase(0), TouchPhase::Moved, "a wheel's");
}

#[test]
fn it_scrolls_on_by_itself_once_the_fingers_lift() {
    assert!(!scroll(&[(TOUCH, 2)]).coasting);
    assert!(!scroll(&[]).coasting);
    for momentum in [1, 2, 3] {
        assert!(scroll(&[(MOMENTUM, momentum)]).coasting, "{momentum}");
    }
}

#[test]
fn natural_scrolling_goes_the_other_way_than_the_fingers() {
    assert!(scroll(&[(INVERTED, 1)]).inverted);
    let event = scroll(&[(INVERTED, 0)]);
    assert!(!event.inverted);
    assert_eq!(event.delta.pixel_delta(px(1.)), point(px(4.), px(3.)));
}
