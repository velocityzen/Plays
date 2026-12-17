//! Where subtitles at the bottom of a picture go, in numbers alone: how
//! far above the bottom the style has them, how far what reaches lower
//! rises (`lift`), and bitmaps risen so on a picture drawn alone, as casts
//! draw them (`risen_alone`). `render` lays text out by the same.

use crate::SubtitleStyle;

/// The least room under subtitles at the bottom, in pixels.
pub const MIN_BOTTOM: f32 = 4.;
/// Subtitles drawn over a picture alone, as screenshots, Picture in Picture
/// and casts draw them, are laid out as on a block showing just it, this
/// tall: tall enough that the font size isn't held to its least or most,
/// so it is `render::theme::FONT_SIZE` of the picture.
pub const TEXT_HEIGHT: f32 = 720.;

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

/// Bitmaps at `rects` (each one's left, top, width and height, as shares
/// of a picture) drawn into the picture alone, as casts draw them: those
/// at the bottom risen together as they are on a block with no controls,
/// to where `style` has text at the bottom go.
pub fn risen_alone(rects: &[[f32; 4]], style: &SubtitleStyle) -> Vec<[f32; 4]> {
    let tall = TEXT_HEIGHT;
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
