//! Plays: the shape an X11 window's size hints ask for.

use super::*;
use crate::{px, size};

/// A window's hints say its shape in the screen's pixels, and leave what
/// else they say as it is; with none, they no longer do.
#[test]
fn a_windows_hints_say_the_shape_it_holds_till_it_holds_none() {
    let hints = WmSizeHints {
        min_size: Some((480, 320)),
        ..Default::default()
    };
    let shape = HeldShape {
        ratio: 16. / 9.,
        base: size(px(2.), px(44.)),
        min: size(px(480.), px(320.)),
    };
    let shaped = shaped_hints(hints, Some(shape), 2.);
    assert_eq!(shaped.min_size, Some((480, 320)));
    assert_eq!(shaped.base_size, Some((4, 88)));
    let (least, most) = shaped.aspect.unwrap();
    for ratio in [least, most] {
        let ratio = ratio.numerator as f32 / ratio.denominator as f32;
        assert!((ratio - shape.ratio).abs() < 0.001, "{ratio}");
    }

    let free = shaped_hints(shaped, None, 2.);
    assert_eq!(free.min_size, Some((480, 320)));
    assert!(free.aspect.is_none() && free.base_size.is_none());
}
