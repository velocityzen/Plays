use gpui::{Bounds, ContentTransform, Pixels, Window};

use crate::media::hdr::gpui_curve;
use crate::media::picture::{Frame, gamma, video_tone_mapping};

/// `frame` drawn at `shown`, its planes converted on the GPU with the gamma
/// for SDR or HDR, tone mapped by HDR10+'s curve for its scene while HDR is
/// tone mapped by it.
pub fn paint(window: &mut Window, shown: Bounds<Pixels>, frame: Frame, content: ContentTransform) {
    let curve = frame
        .scene_curve
        .filter(|_| video_tone_mapping())
        .map(|curve| gpui_curve(&curve));
    window.paint_yuv_frame(shown, frame.frame, gamma(frame.hdr), curve, content);
}
