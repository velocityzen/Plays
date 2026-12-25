//! Plays: the shape an X11 window asks its window manager to hold as the
//! user resizes it (`Window::hold_shape`, see PLAYS.md).

use x11rb::properties::{AspectRatio, WmSizeHints};

use crate::HeldShape;

/// What a ratio is told in, there being no fractions.
const DENOMINATOR: i32 = 10_000;

/// A window's size hints `hints` with `shape`, or with none: its ratio, the
/// least and the most it may be, of what is left of the window over its base
/// size, in the screen's pixels at `scale_factor`.
pub(super) fn shaped_hints(
    hints: WmSizeHints,
    shape: Option<HeldShape>,
    scale_factor: f32,
) -> WmSizeHints {
    let ratio = |shape: HeldShape| {
        let numerator = (shape.ratio * DENOMINATOR as f32).round().max(1.) as i32;
        AspectRatio::new(numerator, DENOMINATOR)
    };
    let pixels = |length: crate::Pixels| (length.0 * scale_factor).round() as i32;
    WmSizeHints {
        aspect: shape.map(|shape| (ratio(shape), ratio(shape))),
        base_size: shape.map(|shape| (pixels(shape.base.width), pixels(shape.base.height))),
        ..hints
    }
}

#[cfg(test)]
#[path = "tests/shaping.rs"]
mod tests;
