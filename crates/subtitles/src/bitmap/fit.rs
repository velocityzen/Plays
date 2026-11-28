//! Where a bitmap track's canvas goes on the picture: stretched over it,
//! as DVD's and DVB's are, or fitted to its height without stretching and
//! centred across, as mpv fits PGS's.

/// Where a canvas fitted to a picture's height goes across it, centred:
/// its left and width, in fractions of the picture's width, past 0 to 1
/// where it's the wider. `canvas` and `picture` are each's width over
/// height as it shows; over all of the picture where either isn't one.
pub fn across(canvas: f32, picture: f32) -> [f32; 2] {
    let width = canvas / picture;
    if width.is_finite() && width > 0.0 {
        [(1.0 - width) / 2.0, width]
    } else {
        [0.0, 1.0]
    }
}

/// The shape a PGS canvas is fitted to on video coded `video` pixels
/// across and down, where that's fixed: SD video's own, 720×480 or
/// 720×576, as the canvas's pixels are the video's, as mpv takes them.
/// Elsewhere none: the shape the picture shows at.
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
