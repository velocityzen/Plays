//! Places subtitles above the bottom of a picture.
//!
//! [`raise_bitmaps`] moves the images of bitmap subtitles. The `render` module
//! uses the same rules for text.

use crate::SubtitleStyle;

/// Smallest space below subtitles at the bottom, in pixels.
pub const MIN_BOTTOM: f32 = 4.;
/// Height for the layout of subtitles on a picture alone, in pixels.
///
/// Screenshots, Picture in Picture and video frames use this layout and then
/// scale it. At this height, the limits on the font size have no effect.
pub const LAYOUT_HEIGHT: f32 = 720.;

/// How far above the bottom of an area `height` tall subtitles at the
/// bottom go, as `style` has it: as much of its height, `MIN_BOTTOM` at
/// the least.
pub(crate) fn above_bottom(height: f32, style: &SubtitleStyle) -> f32 {
    (height * style.position).max(MIN_BOTTOM)
}

/// How far what reaches down to `bottom` rises to come down no lower
/// than `lowest`.
pub(crate) fn lift(bottom: f32, lowest: f32) -> f32 {
    (bottom - lowest).max(0.0)
}

/// Moves bitmap subtitles up to the lowest position that `style` allows.
///
/// Each item of `rects` has the left, top, width and height of an image, as
/// fractions of the picture. The images in the lower half of the picture move
/// up together, so the distances between them do not change. The result has
/// the images in the same order.
pub fn raise_bitmaps(rects: &[[f32; 4]], style: &SubtitleStyle) -> Vec<[f32; 4]> {
    let tall = LAYOUT_HEIGHT;
    let lowest = tall - above_bottom(tall, &style.clamped());
    let at_bottom = |&[_, top, _, height]: &[f32; 4]| (top + height / 2.0) * tall > tall / 2.0;
    let rise = (rects.iter())
        .filter(|rect| at_bottom(rect))
        .map(|&[_, top, _, height]| lift((top + height) * tall, lowest))
        .fold(0.0, f32::max);
    (rects.iter())
        .map(|&rect| match rect {
            [x, top, width, height] if at_bottom(&rect) => {
                [x, (top * tall - rise) / tall, width, height]
            }
            rect => rect,
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/placing.rs"]
mod tests;
