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
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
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
