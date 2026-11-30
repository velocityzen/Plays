use gpui::{Bounds, ContentTransform, Pixels, Window};

use crate::media::picture::{Frame, gamma};

/// `frame` drawn at `shown`, its planes converted on the GPU with the gamma
/// for SDR or HDR.
pub fn paint(window: &mut Window, shown: Bounds<Pixels>, frame: Frame, content: ContentTransform) {
    window.paint_yuv_frame(shown, frame.frame, gamma(frame.hdr), content);
}
