//! Plays: which press the clipboard is set with.

use super::*;

#[test]
fn the_last_press_is_of_a_key_or_a_button() {
    let mut serials = SerialTracker::new();
    assert_eq!(serials.last_press(), 0, "nothing pressed yet");
    serials.update(SerialKind::KeyPress, 5);
    serials.update(SerialKind::MouseEnter, 9);
    assert_eq!(serials.last_press(), 5);
    serials.update(SerialKind::MousePress, 7);
    assert_eq!(serials.last_press(), 7);
    serials.update(SerialKind::KeyPress, 8);
    assert_eq!(serials.last_press(), 8);
}

/// The compositor counts from 0 again after the highest number.
#[test]
fn a_press_after_the_count_starts_again_is_the_last() {
    let mut serials = SerialTracker::new();
    serials.update(SerialKind::KeyPress, u32::MAX - 3);
    serials.update(SerialKind::MousePress, 2);
    assert_eq!(serials.last_press(), 2);
    serials.update(SerialKind::MousePress, u32::MAX - 9);
    assert_eq!(serials.last_press(), u32::MAX - 3);
    serials.update(SerialKind::KeyPress, 1);
    assert_eq!(serials.last_press(), 1);
}
