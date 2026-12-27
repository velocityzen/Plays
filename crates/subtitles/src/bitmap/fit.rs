//! Places the canvas of a bitmap track on the picture.
//!
//! The canvas of DVD and DVB subtitles is stretched over the picture. The
//! canvas of PGS subtitles keeps its shape: it is as tall as the picture and
//! is centered across it.

/// Returns the left and the width of a canvas that is as tall as the picture
/// and centered.
///
/// `canvas` and `picture` are the width divided by the height. The results are
/// fractions of the picture width. They go outside the range 0 to 1 if the
/// canvas is wider than the picture.
///
/// If the ratios are not valid, the canvas covers the whole picture.
pub fn across(canvas: f32, picture: f32) -> [f32; 2] {
    let width = canvas / picture;
    if width.is_finite() && width > 0.0 {
        [(1.0 - width) / 2.0, width]
    } else {
        [0.0, 1.0]
    }
}

/// Returns the width of a PGS canvas divided by its height, for standard
/// definition video.
///
/// `video` is the size of the video in pixels. The canvas for 720 by 480 or
/// 720 by 576 has the shape of these pixel counts, even if the video shows at
/// another ratio. Returns `None` for all other sizes, for which the canvas has
/// the ratio of the picture.
pub fn sd_shape(video: (u32, u32)) -> Option<f32> {
    match video {
        (720, 480) => Some(1.5),
        (720, 576) => Some(1.25),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/fit.rs"]
mod tests;
