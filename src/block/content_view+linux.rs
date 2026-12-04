use gpui::{Bounds, ContentTransform, Pixels, Window};

use crate::media::hdr::{gpui_curve, gpui_shot_curve};
use crate::media::picture::{Frame, gamma, video_tone_mapping};

/// `frame` drawn at `shown`, its planes converted on the GPU with the gamma
/// for SDR or HDR, tone mapped by Dolby Vision's curve for its shot, else
/// HDR10+'s for its scene, while HDR is tone mapped by them.
pub fn paint(window: &mut Window, shown: Bounds<Pixels>, frame: Frame, content: ContentTransform) {
    let on = video_tone_mapping();
    let scene = frame.scene_curve.filter(|_| on).map(|c| gpui_curve(&c));
    let shot = frame.shot_curve.filter(|_| on).map(|c| gpui_shot_curve(&c));
    window.paint_yuv_frame(shown, frame.frame, gamma(frame.hdr), scene, shot, content);
}
